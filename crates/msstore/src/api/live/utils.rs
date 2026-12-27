use std::cmp::min;
use std::collections::HashMap;

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockModeDecrypt, KeyIvInit};
use base64_23::prelude::*;
use hmac::{Hmac, KeyInit, Mac};
use rsa::rand_core::{OsRng, RngCore};
use sha2_11::Sha256;
use zerocopy::IntoBytes;

use crate::api::live::rst;
use crate::models::soap;

type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

fn decrypt_cipher_value(cipher_value: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, rst::RSTError> {
    let (iv, encrypted) = cipher_value
        .split_at_checked(16)
        .ok_or(rst::RSTError::InvalidEncryptedPayload)?;
    let iv: &[u8; 16] = iv
        .try_into()
        .map_err(|_| rst::RSTError::InvalidEncryptedPayload)?;
    let decryptor = Aes256CbcDec::new(key.into(), iv.into());
    let mut plaintext = vec![0; encrypted.len()];
    let plaintext = decryptor
        .decrypt_padded_b2b::<Pkcs7>(encrypted, &mut plaintext)
        .map_err(|_| rst::RSTError::Decryption)?;

    Ok(plaintext.to_vec())
}

/// SP800_108 HMAC with counter
/// - key_usage - KDF_LABEL
/// - context - KDF_CONTEXT
pub fn generate_shared_key(
    key_length: usize,
    in_key: &[u8],
    key_usage: &str,
    context: &[u8],
) -> [u8; 32] {
    let len: usize = 4 + key_usage.len() + 1 + context.len() + 4;
    let mut shared_key_material: Vec<u8> = vec![0; len];

    let mut offset = 0;
    offset += 4;
    shared_key_material[offset..offset + key_usage.len()].copy_from_slice(key_usage.as_bytes());
    offset += key_usage.len();

    // Already zerod
    offset += 1;

    shared_key_material[offset..offset + context.len()].copy_from_slice(context);
    offset += context.len();

    #[expect(clippy::expect_used, reason = "key bit length fits in u32")]
    let key_bit_length = u32::try_from(key_length * 8).expect("key bit length fits in u32");
    shared_key_material[offset..offset + 4].copy_from_slice(&key_bit_length.to_be_bytes());

    offset += 4;

    let mut current_key_length: usize = 0;
    let mut current_hash_count: u32 = 1;

    let mut shared_key = [0; 32];

    while current_key_length < key_length {
        shared_key_material[0..4].copy_from_slice(&current_hash_count.to_be_bytes());

        current_hash_count += 1;

        type HmacSha256 = Hmac<Sha256>;

        #[expect(clippy::expect_used, reason = "HMAC-SHA256 accepts keys of any size")]
        let mut hmac =
            HmacSha256::new_from_slice(in_key).expect("HMAC-SHA256 accepts keys of any size");
        hmac.update(&shared_key_material[..offset]);
        let signature = hmac.finalize().into_bytes();
        let amount = min(signature.len(), key_length - current_key_length);
        shared_key[current_key_length..current_key_length + amount]
            .copy_from_slice(&signature.as_bytes()[0..amount]);
        current_key_length += amount;
    }

    shared_key
}

pub fn generate_nonce() -> [u8; 32] {
    let mut nonce = [0u8; 32];
    _ = OsRng.try_fill_bytes(&mut nonce);
    nonce
}

pub fn sign_xml(
    signature: Option<&super::rst::RSTSignature>,
    nonce: &[u8],
    xml_text: String,
) -> Result<String, rst::RSTBuilderError> {
    let Some(signature) = signature else {
        return Ok(xml_text);
    };
    let key = signature.signing_key(nonce);
    let signed = super::xmldsig::sign(&xml_text, &key)?;
    Ok(signed)
}

pub fn decrypt_soap_encrypted_data<T: serde::de::DeserializeOwned>(
    encrypted_data: Box<soap::EncryptedData>,
    signature: &rst::RSTSignature,
    nonces: &HashMap<String, String>,
) -> Result<T, rst::RSTError> {
    let id = &encrypted_data
        .key_info
        .as_signature()
        .security_token_reference
        .reference
        .uri;

    let nonce = id
        .get(1..)
        .and_then(|key| nonces.get(key))
        .ok_or(rst::RSTError::MissingNonce)?;
    let nonce = BASE64_STANDARD.decode(nonce)?;
    let key = signature.hmac_key(&nonce).ok_or(rst::RSTError::HmacKey)?;
    let cipher_value = BASE64_STANDARD.decode(encrypted_data.cipher_data.cipher_value)?;

    let plaintext = decrypt_cipher_value(&cipher_value, &key)?;
    let result = std::str::from_utf8(&plaintext)?;
    let data = quick_xml::de::from_str::<T>(result)?;

    Ok(data)
}

#[cfg(test)]
mod tests {
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};

    type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;

    use super::decrypt_cipher_value;

    #[test]
    fn rejects_a_payload_without_an_iv() {
        let error = decrypt_cipher_value(&[0; 15], &[0; 32]).unwrap_err();

        assert!(matches!(
            error,
            crate::api::live::rst::RSTError::InvalidEncryptedPayload
        ));
    }

    #[test]
    fn decrypts_plaintext_larger_than_the_old_eight_kib_limit() {
        let plaintext = vec![b'x'; 8192];
        let mut encrypted = vec![0; plaintext.len() + 16];
        let encrypted = Aes256CbcEnc::new((&[0; 32]).into(), (&[0; 16]).into())
            .encrypt_padded_b2b::<Pkcs7>(&plaintext, &mut encrypted)
            .unwrap();
        let mut cipher_value = vec![0; 16];
        cipher_value.extend_from_slice(encrypted);

        assert_eq!(
            decrypt_cipher_value(&cipher_value, &[0; 32]).unwrap(),
            plaintext
        );
    }

    #[test]
    fn xmldsig_matches_bergshamra_golden_vectors_and_rejects_tampering() {
        use crate::api::live::rst::RSTSignature;
        use crate::api::live::xmldsig::{self, SigningKey, XmlDsigError};
        use base64_23::Engine as _;
        use rsa::pkcs8::DecodePrivateKey as _;

        let nonce = [0x42u8; 32];
        let clep_secret = b"synthetic-clep-secret-material-32";
        let tpm_secret = b"synthetic-tpm-secret-material-321";

        let hmac_template = concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" "#,
            r#"xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" "#,
            r#"xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" "#,
            r#"xmlns:ps="http://schemas.microsoft.com/Passport/SoapServices/PPCRL">"#,
            r#"<s:Header>"#,
            r#"<ps:AuthInfo Id="PPAuthInfo"><ps:HostingApp>{TEST}</ps:HostingApp></ps:AuthInfo>"#,
            r#"<wsse:Security>"#,
            r#"<wsu:Timestamp wsu:Id="Timestamp"><wsu:Created>2026-01-01T00:00:00Z</wsu:Created><wsu:Expires>2026-01-01T00:05:00Z</wsu:Expires></wsu:Timestamp>"#,
            r#"<Signature xmlns="http://www.w3.org/2000/09/xmldsig#">"#,
            r#"<SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>"##,
            r##"<SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"/>"##,
            r##"<Reference URI="#RST0"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><DigestValue/></Reference>"##,
            r##"<Reference URI="#Timestamp"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><DigestValue/></Reference>"##,
            r##"<Reference URI="#PPAuthInfo"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><DigestValue/></Reference>"##,
            r#"</SignedInfo>"#,
            r#"<SignatureValue/>"#,
            r#"</Signature>"#,
            r#"</wsse:Security>"#,
            r#"</s:Header>"#,
            r#"<s:Body><wst:RequestSecurityToken xmlns:wst="http://schemas.xmlsoap.org/ws/2005/02/trust" Id="RST0"><wst:RequestType>http://schemas.xmlsoap.org/ws/2005/02/trust/Issue</wst:RequestType></wst:RequestSecurityToken></s:Body>"#,
            r#"</s:Envelope>"#,
        );

        // Golden vectors captured byte-for-byte from bergshamra 0.11.2 + kryptering 0.7.1.
        const GOLDEN_HMAC_SINGLE: &str = concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Header><ps:AuthInfo xmlns:ps="http://schemas.microsoft.com/Passport/SoapServices/PPCRL" Id="PPAuthInfo"><ps:HostingApp>{TEST}</ps:HostingApp></ps:AuthInfo><wsse:Security xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd"><wsu:Timestamp xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" wsu:Id="Timestamp"><wsu:Created>2026-01-01T00:00:00Z</wsu:Created><wsu:Expires>2026-01-01T00:05:00Z</wsu:Expires></wsu:Timestamp><Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></CanonicalizationMethod><SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"></SignatureMethod><Reference URI="#RST0"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>pNtmJfRS48p1/VMaOB171h+tzgXVaujXzPEavZq6glY=</DigestValue></Reference><Reference URI="#Timestamp"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>XsaRHvoUndr+KDYr9yVlX36ESpWZUm8xMJsTI2NZt+U=</DigestValue></Reference><Reference URI="#PPAuthInfo"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>Xg3P6j1iUe2I5lGo7VnKLikSMpj67ziYKNEisSDifEQ=</DigestValue></Reference></SignedInfo><SignatureValue>4ibNRROnFn6grEHiTSgJ/YpN4zBFZjLTVnIJVVwmB6c=</SignatureValue></Signature></wsse:Security></s:Header><s:Body><wst:RequestSecurityToken xmlns:wst="http://schemas.xmlsoap.org/ws/2005/02/trust" Id="RST0"><wst:RequestType>http://schemas.xmlsoap.org/ws/2005/02/trust/Issue</wst:RequestType></wst:RequestSecurityToken></s:Body></s:Envelope>"##,
        );

        const GOLDEN_HMAC_DOUBLE: &str = concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Header><ps:AuthInfo xmlns:ps="http://schemas.microsoft.com/Passport/SoapServices/PPCRL" Id="PPAuthInfo"><ps:HostingApp>{TEST}</ps:HostingApp></ps:AuthInfo><wsse:Security xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd"><wsu:Timestamp xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" wsu:Id="Timestamp"><wsu:Created>2026-01-01T00:00:00Z</wsu:Created><wsu:Expires>2026-01-01T00:05:00Z</wsu:Expires></wsu:Timestamp><Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></CanonicalizationMethod><SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"></SignatureMethod><Reference URI="#RST0"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>pNtmJfRS48p1/VMaOB171h+tzgXVaujXzPEavZq6glY=</DigestValue></Reference><Reference URI="#Timestamp"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>XsaRHvoUndr+KDYr9yVlX36ESpWZUm8xMJsTI2NZt+U=</DigestValue></Reference><Reference URI="#PPAuthInfo"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>Xg3P6j1iUe2I5lGo7VnKLikSMpj67ziYKNEisSDifEQ=</DigestValue></Reference></SignedInfo><SignatureValue>TgshFcBOH6CEXSj8qTGrlFLDDTgpZUz1Xkh7qWcLU/M=</SignatureValue></Signature></wsse:Security></s:Header><s:Body><wst:RequestSecurityToken xmlns:wst="http://schemas.xmlsoap.org/ws/2005/02/trust" Id="RST0"><wst:RequestType>http://schemas.xmlsoap.org/ws/2005/02/trust/Issue</wst:RequestType></wst:RequestSecurityToken></s:Body></s:Envelope>"##,
        );

        const GOLDEN_RSA_PKCS8_B64: &str = "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQDIWXMqJRvov2rpeTlR8EU+7IBj50NZBrpf7JhWJ0KAf3BWoUUPP3LkqkpNBFyuCxKhy0uziFgVhimVaPm0cDpJRNUsadVzoDXiF3RCBjoC1ZmckxU8B4Sy/W5ZdT7nMnPcsRjau7cFaHvknUo/Ri/IDMgGorq3Bd7Yt9ICezQ5brc5c7UN81Rs4oBjen+fuhq5vew+D/b2gfPSSHp6sG2hpCQidEvy6gyFYQuEaI5UKDfy5cEE1a9NwXXt9kGaRiPLy4U9NMyRTUw/C7M4WbIV9r8FxXMOgKYRgbdBMU/XZCp66otaem5yW3xptERGVLt7iNt1TBiHDY/f5u3E/zOZAgMBAAECggEBALJNUT3fur/fozFXjljK4YWHixfeGEThxPpboJOD6x5azEp8ye4xBHpWxztVt3m5JwLQ33VO0T2OofFzdE9OVcEhPiqBodJ+cZXeU7vyuKwPFt+O0qYS9tkozI1W1/2AHDb7cWgxCUgJ3cDu7sXzG9EI9vdY2ZzK37G1nnRQ24CD4ZAMqBxNzZC4nsM/VphT+NXy+/HXACQ4p7lFZ1/KmCZBzt9C8q6VJFj87lUCmf0rDZB0OInoHIP6nKJ0x/+VTsujivfzEsDUmuihGacPbm6Ccr6boCmu5FvloMdzjdP75AuD5t8Zmr8bs4KJTw5tAzbOcCfFq/AVcFyS81TXHkUCgYEA2I6AfP33qKmf7RVr49Dg7PPA3/35G2CUF2FEmXEbhBHRp6VCBDSkFnWPR1jFbtxWvzLITHf5LCQ6Votmr3YXZFHBJsLV9qDHKFh1+7HLjLRFjwx/TOmQuhXsO1nA0TpqxOiFUVuWFlvgOGqp9dl/VZtVUqlGP7GQLrSkJIb8DOcCgYEA7Nc+seghKf+IHsE1Deb8iHe+NmnsSFlZrpeb20qGP5B9U5TXgMqurLIeGPGWAOyz0cY664TW5q64zR4yfdS2/uw918jWAhUHAhyUqYlZzpt/l70PtfWbtMEfzn7JS622IdYBwb/Kb3GqRo3aNzdZ1Jb4FBU2ptrvYxUmr9amK38CgYEAkv2G8VBhfjZEu2RC60uooK2DSYbWQ2L2ojf/nDdN+gMuT6C4gqpIhoYdTsxOlsUwjG8nzd/RXcjpYD0W4hpCHnHvrSOqn9DZ3eTNkJ5KD6N9Y2+UKNyQw/6FbnOpkVsZhbZeZ67G3T5Xn3OnEZ0j9TOOYqFLcYhQ2aL7l1+YThkCgYAwPNbEHWdDyovK18cagcVFdj4DjydUxP4DFVXlIBSftaoQ7+vEi4NwIQcIRYwrvAoT26/8cB3k9gklndTi1ARBf5RI8trDqcy3nWKZ9SOZdQpTuWoNwWxpMDxuLlyJUWQbGB9beticQiZQIGwletyM9AKq9HchHM5M++3ZOnq1uQKBgCAXo5KCGpmdi5ocVtySLdiDW6IeZyPBLHQTS2BELm1bODIryR6bUyJUNu1/4I9QwCFPd3M0Chb+QgW9wvIK4pxyHdam+Fq6w7V/OL7uGAEyPCYw1mPTQhmnfzBHPt5ISPdOB2HOm0zpyDaPFoIEuktAYOJEEzw/Ordp3VTLf9ha";

        const GOLDEN_RSA_SIGNED: &str = concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Header><ps:AuthInfo xmlns:ps="http://schemas.microsoft.com/Passport/SoapServices/PPCRL" Id="PPAuthInfo"><ps:HostingApp>{TEST}</ps:HostingApp></ps:AuthInfo><wsse:Security xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd"><wsu:Timestamp xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" wsu:Id="Timestamp"><wsu:Created>2026-01-01T00:00:00Z</wsu:Created><wsu:Expires>2026-01-01T00:05:00Z</wsu:Expires></wsu:Timestamp><Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></CanonicalizationMethod><SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"></SignatureMethod><Reference URI="#RST0"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>pNtmJfRS48p1/VMaOB171h+tzgXVaujXzPEavZq6glY=</DigestValue></Reference><Reference URI="#Timestamp"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>XsaRHvoUndr+KDYr9yVlX36ESpWZUm8xMJsTI2NZt+U=</DigestValue></Reference><Reference URI="#PPAuthInfo"><Transforms><Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"></Transform></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></DigestMethod><DigestValue>Xg3P6j1iUe2I5lGo7VnKLikSMpj67ziYKNEisSDifEQ=</DigestValue></Reference></SignedInfo><SignatureValue>RgdqJMbKM50NkymP1Q+1GTTtFcFwHIgjZjlnPvYo3XOhIiTkdTgCkSxGh42jhXaEnMdZcVF8Lh0+5uZmQSbq9UxpJhE5r/atTpruVn17XGX8XWERi0Z62pw+iln1M7WvKRAQooJyK1VPqbUI/CFL4E8LbeqlssKD7yHhoyGbskpzbVSc6++8UVGDxhOClb828I6YPItFYHXg82+73eyM7JV6ahjpvuzY0LSuqmqrXkFrh+fpdiz4Bdu4ruJIzG4v+ZCo6uQGrsgAGju6DESJ7UPRQnIj29OimO2cjzT4spo8g5rB4H33E5Rt5hilEuu6TsCdwCgBrhbYP0Gzl2dHAQ==</SignatureValue></Signature></wsse:Security></s:Header><s:Body><wst:RequestSecurityToken xmlns:wst="http://schemas.xmlsoap.org/ws/2005/02/trust" Id="RST0"><wst:RequestType>http://schemas.xmlsoap.org/ws/2005/02/trust/Issue</wst:RequestType></wst:RequestSecurityToken></s:Body></s:Envelope>"##,
        );

        const GOLDEN_PREFIXED_INCLUSIVE: &str = concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Header><wsse:Security xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd"><wsu:Timestamp xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" wsu:Id="_0"><wsu:Created>2026-01-01T00:00:00Z</wsu:Created></wsu:Timestamp><ds:Signature xmlns:ds="http://www.w3.org/2000/09/xmldsig#"><ds:SignedInfo>"#,
            r##"<ds:CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"><ec:InclusiveNamespaces xmlns:ec="http://www.w3.org/2001/10/xml-exc-c14n#" PrefixList="s"></ec:InclusiveNamespaces></ds:CanonicalizationMethod><ds:SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"></ds:SignatureMethod><ds:Reference URI="#_0"><ds:Transforms><ds:Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"><ec:InclusiveNamespaces xmlns:ec="http://www.w3.org/2001/10/xml-exc-c14n#" PrefixList="wsu"></ec:InclusiveNamespaces></ds:Transform></ds:Transforms><ds:DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"></ds:DigestMethod><ds:DigestValue>T4rMGaQ5kMHxoZSCss+Rw6oZ/ukz47VaTl4e82giB3o=</ds:DigestValue></ds:Reference></ds:SignedInfo><ds:SignatureValue>yEbX7OcwPQSu6gDcoaeIQ8YdJW6pGfozdWiN7eRT2H8=</ds:SignatureValue></ds:Signature></wsse:Security></s:Header><s:Body></s:Body></s:Envelope>"##,
        );

        // 1. Single-derived HMAC-SHA256 bit-for-bit match + verify pass + tamper failures.
        let sig_hmac = RSTSignature::Hmac {
            clep_secret,
            tpm_secret: &[],
        };
        let signed_hmac =
            super::sign_xml(Some(&sig_hmac), &nonce, hmac_template.to_string()).unwrap();
        assert_eq!(signed_hmac, GOLDEN_HMAC_SINGLE);
        let hmac_key = sig_hmac.signing_key(&nonce);
        xmldsig::verify(&signed_hmac, &hmac_key).unwrap();

        // Tamper payload body
        let tampered_body = signed_hmac.replace("trust/Issue", "trust/Tampr");
        assert!(matches!(
            xmldsig::verify(&tampered_body, &hmac_key),
            Err(XmlDsigError::InvalidSignature(_))
        ));
        // Tamper SignatureValue
        let tampered_sig = signed_hmac.replace(
            "4ibNRROnFn6grEHiTSgJ/YpN4zBFZjLTVnIJVVwmB6c=",
            "5ibNRROnFn6grEHiTSgJ/YpN4zBFZjLTVnIJVVwmB6c=",
        );
        assert!(matches!(
            xmldsig::verify(&tampered_sig, &hmac_key),
            Err(XmlDsigError::InvalidSignature(_))
        ));
        // Wrong key
        let wrong_key = SigningKey::Hmac([0x99u8; 32]);
        assert!(matches!(
            xmldsig::verify(&signed_hmac, &wrong_key),
            Err(XmlDsigError::InvalidSignature(_))
        ));

        // 2. Double-derived HMAC-SHA256 bit-for-bit match + verify pass.
        let sig_hmac_double = RSTSignature::Hmac {
            clep_secret,
            tpm_secret,
        };
        let signed_hmac_double =
            super::sign_xml(Some(&sig_hmac_double), &nonce, hmac_template.to_string()).unwrap();
        assert_eq!(signed_hmac_double, GOLDEN_HMAC_DOUBLE);
        xmldsig::verify(&signed_hmac_double, &sig_hmac_double.signing_key(&nonce)).unwrap();

        // 3. RSA-SHA256 bit-for-bit match + verify pass + tamper failure.
        let pkcs8_der = base64_23::engine::general_purpose::STANDARD
            .decode(GOLDEN_RSA_PKCS8_B64)
            .unwrap();
        let rsa_key = rsa::RsaPrivateKey::from_pkcs8_der(&pkcs8_der).unwrap();
        let rsa_template = hmac_template.replace(
            "http://www.w3.org/2001/04/xmldsig-more#hmac-sha256",
            "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256",
        );
        let sig_rsa = RSTSignature::Rsa(Box::new(rsa_key));
        let signed_rsa = super::sign_xml(Some(&sig_rsa), &nonce, rsa_template).unwrap();
        assert_eq!(signed_rsa, GOLDEN_RSA_SIGNED);
        let rsa_signing_key = sig_rsa.signing_key(&nonce);
        xmldsig::verify(&signed_rsa, &rsa_signing_key).unwrap();
        let tampered_rsa = signed_rsa.replace("{TEST}", "{EVIL}");
        assert!(matches!(
            xmldsig::verify(&tampered_rsa, &rsa_signing_key),
            Err(XmlDsigError::InvalidSignature(_))
        ));
        // Algorithm/key mismatch (HMAC key against RSA signature)
        assert!(matches!(
            xmldsig::verify(&signed_rsa, &hmac_key),
            Err(XmlDsigError::InvalidSignature(_))
        ));

        // 4. Prefixed ds:Signature with InclusiveNamespaces PrefixList bit-for-bit match + verify.
        let prefixed_template = concat!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" "#,
            r#"xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" "#,
            r#"xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd" "#,
            r#"xmlns:ds="http://www.w3.org/2000/09/xmldsig#">"#,
            r#"<s:Header><wsse:Security>"#,
            r#"<wsu:Timestamp wsu:Id="_0"><wsu:Created>2026-01-01T00:00:00Z</wsu:Created></wsu:Timestamp>"#,
            r#"<ds:Signature>"#,
            r#"<ds:SignedInfo>"#,
            r##"<ds:CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"><ec:InclusiveNamespaces xmlns:ec="http://www.w3.org/2001/10/xml-exc-c14n#" PrefixList="s"/></ds:CanonicalizationMethod>"##,
            r##"<ds:SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"/>"##,
            r##"<ds:Reference URI="#_0"><ds:Transforms><ds:Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"><ec:InclusiveNamespaces xmlns:ec="http://www.w3.org/2001/10/xml-exc-c14n#" PrefixList="wsu"/></ds:Transform></ds:Transforms><ds:DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><ds:DigestValue></ds:DigestValue></ds:Reference>"##,
            r#"</ds:SignedInfo>"#,
            r#"<ds:SignatureValue></ds:SignatureValue>"#,
            r#"</ds:Signature>"#,
            r#"</wsse:Security></s:Header><s:Body/></s:Envelope>"#,
        );
        let signed_prefixed =
            super::sign_xml(Some(&sig_hmac), &nonce, prefixed_template.to_string()).unwrap();
        assert_eq!(signed_prefixed, GOLDEN_PREFIXED_INCLUSIVE);
        xmldsig::verify(&signed_prefixed, &hmac_key).unwrap();
    }
}

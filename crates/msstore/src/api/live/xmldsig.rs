//! Minimal XML-DSig (HMAC-SHA256 and RSASSA-PKCS1-v1_5 SHA-256) signer and
//! verifier for Microsoft Live WS-Trust RST2 SOAP envelopes.
//!
//! Uses `bergshamra-c14n` (`uppsala` DOM + `bergshamra-xml` node sets) for W3C
//! XML Canonicalization and the workspace `hmac`, `sha2`, and `rsa` crates for
//! cryptography, avoiding the full `bergshamra` + `kryptering` multi-algorithm
//! stack.

use std::collections::HashMap;

use base64_23::Engine as _;
use base64_23::engine::general_purpose::STANDARD as BASE64_STANDARD;
use bergshamra_c14n::{C14nMode, C14nSink};
use bergshamra_xml::NodeSet;
use hmac::{Hmac, KeyInit as _, Mac as _};
use rsa::Pkcs1v15Sign;
use rsa::RsaPrivateKey;
use rsa::RsaPublicKey;
use sha2_11::{Digest as _, Sha256};
use uppsala::{Document, NodeId};

const DSIG_NS: &str = "http://www.w3.org/2000/09/xmldsig#";
const EXC_C14N_NS: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const ENVELOPED_SIGNATURE_URI: &str = "http://www.w3.org/2000/09/xmldsig#enveloped-signature";
const DIGEST_SHA256_URI: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const SIG_HMAC_SHA256_URI: &str = "http://www.w3.org/2001/04/xmldsig-more#hmac-sha256";
const SIG_RSA_SHA256_URI: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";

const ID_ATTRS: &[&str] = &["Id", "ID", "id", "AssertionID"];

/// Key material for XML-DSig signing and verification.
pub(crate) enum SigningKey {
    Hmac([u8; 32]),
    Rsa(Box<RsaPrivateKey>),
}

/// Errors produced while canonicalizing, signing, or verifying XML-DSig envelopes.
#[derive(Debug, thiserror::Error)]
pub enum XmlDsigError {
    #[error("XML parse error: {0}")]
    XmlParse(String),
    #[error("XML canonicalization error: {0}")]
    C14n(#[from] bergshamra_core::Error),
    #[error("missing required XML-DSig element: {0}")]
    MissingElement(&'static str),
    #[error("missing required XML-DSig attribute: {0}")]
    MissingAttribute(&'static str),
    #[error("duplicate XML ID attribute: {0}")]
    DuplicateId(String),
    #[error("unresolved XML-DSig reference URI: {0}")]
    UnresolvedReference(String),
    #[error("unsupported XML-DSig algorithm: {0}")]
    UnsupportedAlgorithm(String),
    #[error("invalid XML-DSig base64 value: {0}")]
    Base64(#[from] base64_23::DecodeError),
    #[error("invalid XML-DSig key or cryptographic operation: {0}")]
    Crypto(String),
    #[error("XML-DSig verification failed: {0}")]
    InvalidSignature(String),
}

struct Sha256Sink(Sha256);

impl Sha256Sink {
    fn new() -> Self {
        Self(Sha256::new())
    }

    fn finalize(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

impl C14nSink for Sha256Sink {
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

/// Canonicalize `xml` with Exclusive C14N and fill all `<DigestValue>` and
/// `<SignatureValue>` placeholders in the first `<Signature>` element.
pub(crate) fn sign(xml: &str, key: &SigningKey) -> Result<String, XmlDsigError> {
    let min_bytes = bergshamra_c14n::canonicalize(xml, C14nMode::Exclusive, None, &[] as &[&str])?;
    let mut result_xml = String::from_utf8(min_bytes)
        .map_err(|e| XmlDsigError::XmlParse(format!("canonicalized XML is not UTF-8: {e}")))?;

    let (c14n_mode, inclusive_prefixes, sig_method_uri, ref_count) = {
        let doc = uppsala::parse(&result_xml).map_err(|e| XmlDsigError::XmlParse(e.to_string()))?;
        let _id_map = build_id_map(&doc)?;
        let sig_node = find_element(&doc, DSIG_NS, "Signature")
            .ok_or(XmlDsigError::MissingElement("Signature"))?;
        let signed_info = find_child_element(&doc, sig_node, DSIG_NS, "SignedInfo")
            .ok_or(XmlDsigError::MissingElement("SignedInfo"))?;
        let (c14n_mode, inclusive_prefixes) = read_c14n_method(&doc, signed_info)?;
        let sig_method_uri = read_signature_method(&doc, signed_info)?;
        let ref_count = find_child_elements(&doc, signed_info, DSIG_NS, "Reference").len();
        (c14n_mode, inclusive_prefixes, sig_method_uri, ref_count)
    };

    result_xml.reserve(4096);

    for ref_idx in 0..ref_count {
        let replacement = {
            let doc =
                uppsala::parse(&result_xml).map_err(|e| XmlDsigError::XmlParse(e.to_string()))?;
            let id_map = build_id_map(&doc)?;
            let sig_node = find_element(&doc, DSIG_NS, "Signature")
                .ok_or(XmlDsigError::MissingElement("Signature"))?;
            let signed_info = find_child_element(&doc, sig_node, DSIG_NS, "SignedInfo")
                .ok_or(XmlDsigError::MissingElement("SignedInfo"))?;
            let refs = find_child_elements(&doc, signed_info, DSIG_NS, "Reference");
            let reference = *refs
                .get(ref_idx)
                .ok_or(XmlDsigError::MissingElement("Reference"))?;

            let digest = compute_reference_digest(&doc, &id_map, sig_node, reference)?;
            let digest_b64 = BASE64_STANDARD.encode(digest);
            let digest_val_node = find_child_element(&doc, reference, DSIG_NS, "DigestValue")
                .ok_or(XmlDsigError::MissingElement("DigestValue"))?;
            let existing = doc.text_content_deep(digest_val_node);
            if existing.trim().is_empty() {
                Some((element_replacement(&doc, digest_val_node)?, digest_b64))
            } else {
                None
            }
        };

        if let Some(((range, tag), b64)) = replacement {
            let formatted = format!("<{tag}>{b64}</{tag}>");
            result_xml.replace_range(range, &formatted);
        }
    }

    let (sig_replacement, c14n_signed_info, hmac_output_bits) = {
        let doc = uppsala::parse(&result_xml).map_err(|e| XmlDsigError::XmlParse(e.to_string()))?;
        let sig_node = find_element(&doc, DSIG_NS, "Signature")
            .ok_or(XmlDsigError::MissingElement("Signature"))?;
        let signed_info = find_child_element(&doc, sig_node, DSIG_NS, "SignedInfo")
            .ok_or(XmlDsigError::MissingElement("SignedInfo"))?;
        let sig_val_node = find_child_element(&doc, sig_node, DSIG_NS, "SignatureValue")
            .ok_or(XmlDsigError::MissingElement("SignatureValue"))?;
        let hmac_bits = read_hmac_output_length(&doc, signed_info)?;

        let signed_info_ns = NodeSet::tree_without_comments(signed_info, &doc);
        let c14n_signed_info = bergshamra_c14n::canonicalize_doc(
            &doc,
            c14n_mode,
            Some(&signed_info_ns),
            &inclusive_prefixes,
        )?;
        let replacement = element_replacement(&doc, sig_val_node)?;
        (replacement, c14n_signed_info, hmac_bits)
    };

    let sig_bytes = compute_signature(&sig_method_uri, key, &c14n_signed_info, hmac_output_bits)?;
    let sig_b64 = BASE64_STANDARD.encode(&sig_bytes);
    let (range, tag) = sig_replacement;
    let formatted = format!("<{tag}>{sig_b64}</{tag}>");
    result_xml.replace_range(range, &formatted);
    Ok(result_xml)
}

/// Verify the first `<Signature>` element in `xml` against `key`.
pub(crate) fn verify(xml: &str, key: &SigningKey) -> Result<(), XmlDsigError> {
    let doc = uppsala::parse(xml).map_err(|e| XmlDsigError::XmlParse(e.to_string()))?;
    let id_map = build_id_map(&doc)?;

    let sig_node = find_element(&doc, DSIG_NS, "Signature")
        .ok_or(XmlDsigError::MissingElement("Signature"))?;
    let signed_info = find_child_element(&doc, sig_node, DSIG_NS, "SignedInfo")
        .ok_or(XmlDsigError::MissingElement("SignedInfo"))?;
    let (c14n_mode, inclusive_prefixes) = read_c14n_method(&doc, signed_info)?;
    let sig_method_uri = read_signature_method(&doc, signed_info)?;
    let hmac_bits = read_hmac_output_length(&doc, signed_info)?;

    let refs = find_child_elements(&doc, signed_info, DSIG_NS, "Reference");
    if refs.is_empty() {
        return Err(XmlDsigError::InvalidSignature(
            "no Reference elements in SignedInfo".into(),
        ));
    }

    for reference in refs {
        let computed = compute_reference_digest(&doc, &id_map, sig_node, reference)?;
        let digest_val_node = find_child_element(&doc, reference, DSIG_NS, "DigestValue")
            .ok_or(XmlDsigError::MissingElement("DigestValue"))?;
        let expected_b64 = strip_ascii_whitespace(&doc.text_content_deep(digest_val_node));
        let expected = BASE64_STANDARD.decode(&expected_b64)?;
        if !ct_eq(&computed, &expected) {
            let uri = doc
                .element(reference)
                .and_then(|e| e.get_attribute("URI"))
                .unwrap_or("");
            return Err(XmlDsigError::InvalidSignature(format!(
                "digest mismatch for reference {uri}"
            )));
        }
    }

    let sig_val_node = find_child_element(&doc, sig_node, DSIG_NS, "SignatureValue")
        .ok_or(XmlDsigError::MissingElement("SignatureValue"))?;
    let sig_b64 = strip_ascii_whitespace(&doc.text_content_deep(sig_val_node));
    let sig_bytes = BASE64_STANDARD.decode(&sig_b64)?;

    let signed_info_ns = NodeSet::tree_without_comments(signed_info, &doc);
    let c14n_signed_info = bergshamra_c14n::canonicalize_doc(
        &doc,
        c14n_mode,
        Some(&signed_info_ns),
        &inclusive_prefixes,
    )?;

    verify_signature(
        &sig_method_uri,
        key,
        &c14n_signed_info,
        &sig_bytes,
        hmac_bits,
    )
}

fn compute_reference_digest(
    doc: &Document<'_>,
    id_map: &HashMap<String, NodeId>,
    sig_node: NodeId,
    reference: NodeId,
) -> Result<[u8; 32], XmlDsigError> {
    let uri = doc
        .element(reference)
        .and_then(|e| e.get_attribute("URI"))
        .unwrap_or("");

    let digest_method = find_child_element(doc, reference, DSIG_NS, "DigestMethod")
        .ok_or(XmlDsigError::MissingElement("DigestMethod"))?;
    let digest_uri = doc
        .element(digest_method)
        .and_then(|e| e.get_attribute("Algorithm"))
        .ok_or(XmlDsigError::MissingAttribute("Algorithm on DigestMethod"))?;
    if digest_uri != DIGEST_SHA256_URI {
        return Err(XmlDsigError::UnsupportedAlgorithm(format!(
            "DigestMethod: {digest_uri}"
        )));
    }

    let mut node_set = if uri.is_empty() {
        NodeSet::all_without_comments(doc)
    } else if let Some(fragment) = uri.strip_prefix('#') {
        let target = id_map
            .get(fragment)
            .copied()
            .ok_or_else(|| XmlDsigError::UnresolvedReference(uri.to_string()))?;
        NodeSet::tree_without_comments(target, doc)
    } else {
        return Err(XmlDsigError::UnresolvedReference(uri.to_string()));
    };

    let mut c14n_mode = C14nMode::Inclusive;
    let mut inclusive_prefixes: Vec<String> = Vec::new();
    if let Some(transforms) = find_child_element(doc, reference, DSIG_NS, "Transforms") {
        for transform in find_child_elements(doc, transforms, DSIG_NS, "Transform") {
            let alg = doc
                .element(transform)
                .and_then(|e| e.get_attribute("Algorithm"))
                .ok_or(XmlDsigError::MissingAttribute("Algorithm on Transform"))?;
            if alg == ENVELOPED_SIGNATURE_URI {
                let sig_tree = NodeSet::tree_with_comments(sig_node, doc);
                node_set = node_set.subtract(&sig_tree);
            } else if let Some(mode) = C14nMode::from_uri(alg) {
                c14n_mode = mode;
                inclusive_prefixes = read_inclusive_prefixes(doc, transform);
            } else {
                return Err(XmlDsigError::UnsupportedAlgorithm(format!(
                    "Transform: {alg}"
                )));
            }
        }
    }

    let mut sink = Sha256Sink::new();
    bergshamra_c14n::canonicalize_doc_to(
        doc,
        c14n_mode,
        Some(&node_set),
        &inclusive_prefixes,
        &mut sink,
    )?;
    Ok(sink.finalize())
}

fn compute_signature(
    sig_method_uri: &str,
    key: &SigningKey,
    c14n_signed_info: &[u8],
    hmac_output_bits: Option<usize>,
) -> Result<Vec<u8>, XmlDsigError> {
    match (sig_method_uri, key) {
        (SIG_HMAC_SHA256_URI, SigningKey::Hmac(secret)) => {
            type HmacSha256 = Hmac<Sha256>;
            let mut mac = HmacSha256::new_from_slice(secret)
                .map_err(|e| XmlDsigError::Crypto(e.to_string()))?;
            mac.update(c14n_signed_info);
            let mut out = mac.finalize().into_bytes().to_vec();
            if let Some(bits) = hmac_output_bits {
                let bytes = validated_hmac_output_bytes(bits, out.len())?;
                out.truncate(bytes);
            }
            Ok(out)
        }
        (SIG_RSA_SHA256_URI, SigningKey::Rsa(private_key)) => {
            let digest: [u8; 32] = Sha256::digest(c14n_signed_info).into();
            private_key
                .sign(Pkcs1v15Sign::new::<sha2::Sha256>(), &digest)
                .map_err(|e| XmlDsigError::Crypto(e.to_string()))
        }
        (SIG_HMAC_SHA256_URI, _) | (SIG_RSA_SHA256_URI, _) => Err(XmlDsigError::Crypto(format!(
            "key type does not match SignatureMethod {sig_method_uri}"
        ))),
        _ => Err(XmlDsigError::UnsupportedAlgorithm(format!(
            "SignatureMethod: {sig_method_uri}"
        ))),
    }
}

fn verify_signature(
    sig_method_uri: &str,
    key: &SigningKey,
    c14n_signed_info: &[u8],
    sig_bytes: &[u8],
    hmac_output_bits: Option<usize>,
) -> Result<(), XmlDsigError> {
    match (sig_method_uri, key) {
        (SIG_HMAC_SHA256_URI, SigningKey::Hmac(secret)) => {
            type HmacSha256 = Hmac<Sha256>;
            let mut mac = HmacSha256::new_from_slice(secret)
                .map_err(|e| XmlDsigError::Crypto(e.to_string()))?;
            mac.update(c14n_signed_info);
            let mut expected = mac.finalize().into_bytes().to_vec();
            if let Some(bits) = hmac_output_bits {
                let bytes = validated_hmac_output_bytes(bits, expected.len())?;
                expected.truncate(bytes);
            }
            if ct_eq(&expected, sig_bytes) {
                Ok(())
            } else {
                Err(XmlDsigError::InvalidSignature(
                    "HMAC-SHA256 signature mismatch".into(),
                ))
            }
        }
        (SIG_RSA_SHA256_URI, SigningKey::Rsa(private_key)) => {
            let digest: [u8; 32] = Sha256::digest(c14n_signed_info).into();
            let public_key = RsaPublicKey::from(private_key.as_ref());
            public_key
                .verify(Pkcs1v15Sign::new::<sha2::Sha256>(), &digest, sig_bytes)
                .map_err(|e| {
                    XmlDsigError::InvalidSignature(format!("RSA-SHA256 verification failed: {e}"))
                })
        }
        (SIG_HMAC_SHA256_URI, _) | (SIG_RSA_SHA256_URI, _) => Err(XmlDsigError::InvalidSignature(
            format!("key type does not match SignatureMethod {sig_method_uri}"),
        )),
        _ => Err(XmlDsigError::UnsupportedAlgorithm(format!(
            "SignatureMethod: {sig_method_uri}"
        ))),
    }
}

fn validated_hmac_output_bytes(bits: usize, full_bytes: usize) -> Result<usize, XmlDsigError> {
    let min_bits = (full_bytes * 8 / 2).max(80);
    if bits < min_bits || bits > full_bytes * 8 || !bits.is_multiple_of(8) {
        return Err(XmlDsigError::InvalidSignature(format!(
            "invalid HMACOutputLength: {bits}"
        )));
    }
    Ok(bits / 8)
}

fn read_c14n_method(
    doc: &Document<'_>,
    signed_info: NodeId,
) -> Result<(C14nMode, Vec<String>), XmlDsigError> {
    let node = find_child_element(doc, signed_info, DSIG_NS, "CanonicalizationMethod")
        .ok_or(XmlDsigError::MissingElement("CanonicalizationMethod"))?;
    let uri = doc
        .element(node)
        .and_then(|e| e.get_attribute("Algorithm"))
        .ok_or(XmlDsigError::MissingAttribute(
            "Algorithm on CanonicalizationMethod",
        ))?;
    let mode = C14nMode::from_uri(uri)
        .ok_or_else(|| XmlDsigError::UnsupportedAlgorithm(format!("C14N: {uri}")))?;
    let prefixes = read_inclusive_prefixes(doc, node);
    Ok((mode, prefixes))
}

fn read_signature_method(doc: &Document<'_>, signed_info: NodeId) -> Result<String, XmlDsigError> {
    let node = find_child_element(doc, signed_info, DSIG_NS, "SignatureMethod")
        .ok_or(XmlDsigError::MissingElement("SignatureMethod"))?;
    doc.element(node)
        .and_then(|e| e.get_attribute("Algorithm"))
        .map(str::to_owned)
        .ok_or(XmlDsigError::MissingAttribute(
            "Algorithm on SignatureMethod",
        ))
}

fn read_hmac_output_length(
    doc: &Document<'_>,
    signed_info: NodeId,
) -> Result<Option<usize>, XmlDsigError> {
    let Some(sig_method) = find_child_element(doc, signed_info, DSIG_NS, "SignatureMethod") else {
        return Ok(None);
    };
    let Some(node) = find_child_element(doc, sig_method, DSIG_NS, "HMACOutputLength") else {
        return Ok(None);
    };
    let text = doc.text_content_deep(node);
    let parsed = text
        .trim()
        .parse::<usize>()
        .map_err(|_| XmlDsigError::InvalidSignature("non-numeric HMACOutputLength".into()))?;
    Ok(Some(parsed))
}

fn read_inclusive_prefixes(doc: &Document<'_>, parent: NodeId) -> Vec<String> {
    let Some(inc) = find_child_element(doc, parent, EXC_C14N_NS, "InclusiveNamespaces") else {
        return Vec::new();
    };
    doc.element(inc)
        .and_then(|e| e.get_attribute("PrefixList"))
        .map(|list| list.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn element_replacement(
    doc: &Document<'_>,
    node: NodeId,
) -> Result<(std::ops::Range<usize>, String), XmlDsigError> {
    let range = doc
        .node_range(node)
        .ok_or_else(|| XmlDsigError::XmlParse("missing source range for XML-DSig node".into()))?;
    let tag = doc
        .element(node)
        .map(|e| e.name.prefixed_name().into_owned())
        .ok_or_else(|| XmlDsigError::XmlParse("XML-DSig target is not an element".into()))?;
    Ok((range, tag))
}

fn build_id_map(doc: &Document<'_>) -> Result<HashMap<String, NodeId>, XmlDsigError> {
    let mut map = HashMap::new();
    let mut stack = vec![doc.root()];
    while let Some(node) = stack.pop() {
        if let Some(elem) = doc.element(node) {
            for attr in &elem.attributes {
                if ID_ATTRS.contains(&attr.name.local_name.as_ref()) && !attr.value.is_empty() {
                    if map.insert(attr.value.to_string(), node).is_some() {
                        return Err(XmlDsigError::DuplicateId(attr.value.to_string()));
                    }
                    break;
                }
            }
        }
        let children = doc.children(node);
        for &child in children.iter().rev() {
            stack.push(child);
        }
    }
    Ok(map)
}

fn find_element(doc: &Document<'_>, ns_uri: &str, local_name: &str) -> Option<NodeId> {
    let mut stack = vec![doc.root()];
    while let Some(node) = stack.pop() {
        if let Some(elem) = doc.element(node)
            && elem.matches_name_ns(ns_uri, local_name)
        {
            return Some(node);
        }
        for &child in doc.children(node).iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn find_child_element(
    doc: &Document<'_>,
    parent: NodeId,
    ns_uri: &str,
    local_name: &str,
) -> Option<NodeId> {
    doc.children(parent).iter().copied().find(|&child| {
        doc.element(child)
            .is_some_and(|e| e.matches_name_ns(ns_uri, local_name))
    })
}

fn find_child_elements(
    doc: &Document<'_>,
    parent: NodeId,
    ns_uri: &str,
    local_name: &str,
) -> Vec<NodeId> {
    doc.children(parent)
        .iter()
        .copied()
        .filter(|&child| {
            doc.element(child)
                .is_some_and(|e| e.matches_name_ns(ns_uri, local_name))
        })
        .collect()
}

fn strip_ascii_whitespace(s: &str) -> String {
    s.chars().filter(|c| !c.is_ascii_whitespace()).collect()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_id_and_missing_references() {
        let dup_xml = concat!(
            r#"<Root><A Id="x">1</A><B Id="x">2</B>"#,
            r#"<Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>"##,
            r##"<SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"/>"##,
            r##"<Reference URI="#x"><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><DigestValue/></Reference>"##,
            r#"</SignedInfo><SignatureValue/></Signature></Root>"#,
        );
        let key = SigningKey::Hmac([0x11u8; 32]);
        assert!(matches!(
            sign(dup_xml, &key),
            Err(XmlDsigError::DuplicateId(_))
        ));

        let no_ref_xml = concat!(
            r#"<Root><Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>"##,
            r##"<SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"/>"##,
            r#"</SignedInfo><SignatureValue>AAAA</SignatureValue></Signature></Root>"#,
        );
        assert!(matches!(
            verify(no_ref_xml, &key),
            Err(XmlDsigError::InvalidSignature(_))
        ));
    }

    #[test]
    fn rejects_unsupported_transform_and_short_hmac_truncation() {
        let bad_transform = concat!(
            r#"<Root Id="r"><Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>"#,
            r##"<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>"##,
            r##"<SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#hmac-sha256"/>"##,
            r##"<Reference URI="#r"><Transforms><Transform Algorithm="http://example.invalid/xslt"/></Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><DigestValue/></Reference>"##,
            r#"</SignedInfo><SignatureValue/></Signature></Root>"#,
        );
        let key = SigningKey::Hmac([0x22u8; 32]);
        assert!(matches!(
            sign(bad_transform, &key),
            Err(XmlDsigError::UnsupportedAlgorithm(_))
        ));

        assert!(validated_hmac_output_bytes(128, 32).is_ok());
        assert!(validated_hmac_output_bytes(64, 32).is_err());
        assert!(validated_hmac_output_bytes(130, 32).is_err());
    }
}

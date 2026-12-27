use crate::api::live::xmldsig::XmlDsigError;

#[derive(thiserror::Error, Debug)]
pub enum RSTError {
    #[error("Error making a request {0:?}")]
    Request(#[from] reqwest::Error),
    #[error("Error serializing request {0:?}")]
    Serialization(#[from] quick_xml::SeError),
    #[error("Error deserializing response {0:?}")]
    Deserialization(#[from] quick_xml::DeError),
    #[error("Unable to decode base64")]
    Base64(#[from] base64_23::DecodeError),
    #[error("Error processing XML for verification {0:?}")]
    XmlDsig(#[from] XmlDsigError),
    #[error("Error building RST request {0:?}")]
    Builder(#[from] RSTBuilderError),

    #[error("Response is malformed, unable to find nonce for decryption")]
    MissingNonce,
    #[error("Unexpected error deriving hmac key")]
    HmacKey,
    #[error("Response contains an invalid encrypted payload")]
    InvalidEncryptedPayload,
    #[error("Unable to decrypt response")]
    Decryption,
    #[error("Decrypted response is not valid UTF-8")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("The signature verification failed - {0}")]
    InvalidResponseSignature(String),
}

#[derive(thiserror::Error, Debug)]
pub enum RSTBuilderError {
    #[error("Error serializing request")]
    Serialization(#[from] quick_xml::SeError),
    #[error("Error derializing token data")]
    Deserialization(#[from] quick_xml::DeError),
    #[error("Error processing XML for signing {0:?}")]
    XmlDsig(#[from] XmlDsigError),
    #[error("Builder was provided with invalid set of tokens")]
    UnsupportedTokenCombination,
}

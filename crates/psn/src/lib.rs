//! Unofficial PlayStation Network API client for reading a user's played
//! PlayStation library, playtime, play counts, and played timestamps.
//!
//! * Sign-in ([`auth`]): exchanges a 64-character NPSSO cookie token (copied
//!   from `https://ca.account.sony.com/api/v1/ssocookie`) through Sony's mobile
//!   OAuth 2.0 authorization-code flow (`ca.account.sony.com`) for a JWT access
//!   token and refresh token.
//! * Game list ([`api`]): fetches paginated titles from
//!   `m.np.playstation.com/api/gamelist/v2/users/me/titles`.
//!
//! Tokens, NPSSO cookies, and authorization headers are kept out of `Debug`
//! output, logs, and errors. This crate has zero dependency on `irori-core`.

#![forbid(unsafe_code)]

mod api;
pub mod auth;
pub mod model;
#[cfg(test)]
mod tests;

pub use api::{Client, Endpoints, MAX_AUTH_BYTES, MAX_GAMELIST_BYTES, PsnError};
pub use auth::{
    AccountIdentity, BASIC_AUTH, CLIENT_ID, LOGIN_CAPTURE, LOGIN_URL, NPSSO_LEN, OAUTH_USER_AGENT,
    REDIRECT_URI, SCOPE, X_REQUESTED_WITH, extract_npsso, identity_from_jwt,
};
pub use model::{Title, TitlesPage, Tokens, parse_play_duration};

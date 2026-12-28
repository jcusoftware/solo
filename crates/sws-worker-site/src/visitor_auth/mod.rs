//! Shared visitor identity layer (`#128`, `#129`).
//!
//! Strictly separated from Studio auth: distinct D1 database (`DB`), distinct
//! `__Host-` cookie names, OAuth-only by default (zero passwords stored), and
//! opt-in magic-link sign-in gated behind `VISITOR_MAGIC_LINK_ENABLED="true"`
//! plus BYO email provider credentials (`RESEND_API_KEY` + `RESEND_FROM`).

pub mod cookie;
pub mod magic_link;
pub mod oauth;
pub mod policy;
pub mod sql;

#[cfg(target_arch = "wasm32")]
pub mod http;

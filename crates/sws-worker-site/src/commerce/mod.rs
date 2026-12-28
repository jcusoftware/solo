//! Commerce engine for `sws-worker-site` (`#132`–`#138`).
//!
//! All price, discount, gift-card, shipping, tax, and digital entitlement
//! calculations are authoritative server-side in minor integer units.

pub mod accounts;
pub mod cart;
pub mod catalog;
pub mod currency;
pub mod digital;
pub mod discounts;
pub mod payments;
pub mod recovery;
pub mod reviews;
pub mod shipping;
pub mod sql;
pub mod subscriptions;
pub mod tax;

#[cfg(target_arch = "wasm32")]
pub mod growth_http;
#[cfg(target_arch = "wasm32")]
pub mod http;

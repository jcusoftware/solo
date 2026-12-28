//! Commerce engine for `sws-worker-site` (`#132`–`#138`).
//!
//! All price, discount, gift-card, shipping, tax, and digital entitlement
//! calculations are authoritative server-side in minor integer units.

pub mod cart;
pub mod catalog;
pub mod digital;
pub mod discounts;
pub mod payments;
pub mod shipping;
pub mod sql;
pub mod tax;

#[cfg(target_arch = "wasm32")]
pub mod http;

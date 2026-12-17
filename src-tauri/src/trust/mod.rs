//! Zentrale Vertrauensverwaltung (GL-SEC-003/004/005).
//!
//! Alle kryptografischen Prüfungen und Vertrauensentscheidungen laufen ausschließlich durch
//! [`TrustManager`]. Andere Module (Installer, Katalog) rufen nur dessen Methoden auf.

pub mod key_store;
pub mod manifest;
pub mod publisher;
pub mod revocation;
pub mod signature;
pub mod trust_manager;

pub use trust_manager::{PackageContext, TrustManager};

use std::sync::Arc;

use rustls::crypto::CryptoProvider;

// Ring lacks post-quantum key exchange, which the loopback mock does not need.
// Keep the mock on the same provider as the production reqwest client without
// adding the AWS-LC C/CMake build to the workspace.
#[allow(deprecated)]
pub(super) fn tls_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

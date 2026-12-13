//! Our own service (`pled.sh`): how a request to it introduces itself.
//!
//! Both editions talk to the same URLs; the server tells them apart by the `User-Agent`
//! ([`user_agent`]). Third-party requests (providers, marketplace, web search) never use it.

/// The product name in the `User-Agent` of the harness (this repository's binary).
pub const USER_AGENT_PRODUCT: &str = "Pled-Harness";

/// `Pled-Harness/1.2.0 (linux; x86_64-v4)`: product, version, OS and CPU architecture,
/// the latter with the release variant the build script baked in (`PLED_BUILD_VARIANT`:
/// `v3`, `v4` or `musl`). A development build has no variant: `(linux; x86_64)`.
pub fn user_agent() -> String {
    format_user_agent(
        USER_AGENT_PRODUCT,
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        option_env!("PLED_BUILD_VARIANT"),
    )
}

/// The pure part of [`user_agent`].
pub fn format_user_agent(
    product: &str,
    version: &str,
    os: &str,
    arch: &str,
    variant: Option<&str>,
) -> String {
    match variant.filter(|v| !v.is_empty()) {
        Some(variant) => format!("{product}/{version} ({os}; {arch}-{variant})"),
        None => format!("{product}/{version} ({os}; {arch})"),
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;

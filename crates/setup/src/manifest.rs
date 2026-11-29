//! Pinned release files. The SHA-256 of each file is the `digest` GitHub publishes for the release
//! asset, copied here when the version is reviewed (`scripts/toolchain-manifest.sh` prints them).
//! A release file replaced after that review no longer matches and is refused.

/// One downloadable archive for one platform.
#[derive(Clone, Copy, Debug)]
pub struct Release {
    pub version: &'static str,
    pub url: &'static str,
    /// Exact download size in bytes.
    pub size: u64,
    pub sha256: &'static str,
    /// What the unpacked archive takes, roughly; shown before downloading.
    pub unpacked_estimate: u64,
}

const MB: u64 = 1_000_000;

pub const TYPST_VERSION: &str = "0.15.1";
pub const TINYTEX_VERSION: &str = "2026.11";

macro_rules! typst {
    ($target:literal, $size:literal, $sha:literal) => {
        Release {
            version: TYPST_VERSION,
            url: concat!("https://github.com/typst/typst/releases/download/v0.15.1/typst-", $target, ".tar.xz"),
            size: $size,
            sha256: $sha,
            unpacked_estimate: 56 * MB,
        }
    };
}

macro_rules! tinytex {
    ($platform:literal, $size:literal, $sha:literal) => {
        Release {
            version: TINYTEX_VERSION,
            url: concat!("https://github.com/rstudio/tinytex-releases/releases/download/v2026.11/TinyTeX-1-", $platform, "-v2026.11.tar.xz"),
            size: $size,
            sha256: $sha,
            unpacked_estimate: 210 * MB,
        }
    };
}

/// Typst for this platform, if there is a release file for it.
pub fn typst() -> Option<Release> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(typst!("x86_64-unknown-linux-musl", 17462992, "a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c"))
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(typst!("aarch64-unknown-linux-musl", 16216812, "5aa8d74a3d906e60ea12a66ac2f37f8eef1b14cbad7182a745e393a10c23dcee"))
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(typst!("aarch64-apple-darwin", 14438168, "48f62ed034aa3a7978309579ac6ca00045e2ef0da73114e8af27cfd8e74dc05a"))
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some(typst!("x86_64-apple-darwin", 15635600, "7f9fdd9584866245de9a79e0add8f9236fae6f40a8a45e2c4771ccc14db4e0fa"))
    } else {
        None
    }
}

/// TinyTeX-1 for this platform, if there is a release file for it.
pub fn tinytex() -> Option<Release> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(tinytex!("linux-x86_64", 53616060, "5b75befa848deae702ae6fa12ff0eef3f110d7e4e2a979ae99f101eba3c9c70d"))
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(tinytex!("linux-arm64", 53792928, "b351c365e4085a179c8d76fddadff612d4e4fd16a946953fb8b9d331f4f7344a"))
    } else if cfg!(target_os = "macos") {
        Some(tinytex!("darwin", 67211812, "9416a257c4caea2f82351fa2f89252b8bd75dceeb0ce6e442d25530b1922a02d"))
    } else {
        None
    }
}

/// What `tlmgr install biber biblatex` adds, roughly.
pub const BIBER_ESTIMATE: u64 = 35 * MB;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_files_are_https_with_a_full_digest() {
        for release in [typst(), tinytex()].into_iter().flatten() {
            assert!(release.url.starts_with("https://github.com/"), "{}", release.url);
            assert_eq!(release.sha256.len(), 64);
            assert!(release.sha256.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()));
            assert!(release.size > MB && release.unpacked_estimate > release.size);
        }
    }
}

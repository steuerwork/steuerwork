//! The container build stays consistent with the rest of the repository.

/// The `X.Y.Z` in `text` after `prefix`, up to the next character that is
/// neither a digit nor a dot.
fn version_after<'a>(text: &'a str, prefix: &str) -> &'a str {
    let start = text.find(prefix).expect(prefix) + prefix.len();
    let rest = &text[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn builder_uses_the_pinned_rust_version() {
    let toolchain = include_str!("../rust-toolchain.toml");
    let containerfile = include_str!("../Containerfile");
    let pinned = version_after(toolchain, "channel = \"");
    let builder = version_after(containerfile, "FROM docker.io/library/rust:");
    assert!(!pinned.is_empty());
    assert_eq!(builder, pinned);
}

#[test]
fn base_images_are_pinned_by_digest() {
    for file in [
        include_str!("../Containerfile"),
        include_str!("../compose.yaml"),
    ] {
        for line in file.lines().map(str::trim) {
            let image = line
                .strip_prefix("FROM ")
                .or_else(|| line.strip_prefix("image: "));
            if let Some(image) = image {
                let local = image.starts_with("localhost/");
                assert!(local || image.contains("@sha256:"), "{line}");
            }
        }
    }
}

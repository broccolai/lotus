use std::cmp::Ordering;

use semver::Version;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Stable,
    Alpha,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Publication {
    Stable,
    Prerelease,
    Draft,
}

impl Channel {
    pub fn allows(self, version: &Version, publication: Publication) -> bool {
        match (self, publication) {
            (_, Publication::Draft) | (Self::Stable, Publication::Prerelease) => false,
            (Self::Stable, Publication::Stable) => version.pre.is_empty(),
            (Self::Alpha, _) => true,
        }
    }
}

/// A candidate with feed-specific metadata attached.
pub struct Release<T> {
    pub version: Version,
    pub publication: Publication,
    pub metadata: T,
}

pub fn latest<T>(
    releases: impl IntoIterator<Item = Release<T>>,
    channel: Channel,
) -> Option<Release<T>> {
    releases
        .into_iter()
        .filter(|release| channel.allows(&release.version, release.publication))
        .max_by(|left, right| left.version.cmp_precedence(&right.version))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateStatus {
    Available,
    Current,
    Ahead,
}

pub fn compare(current: &Version, release: &Version) -> UpdateStatus {
    match release.cmp_precedence(current) {
        Ordering::Greater => UpdateStatus::Available,
        Ordering::Equal => UpdateStatus::Current,
        Ordering::Less => UpdateStatus::Ahead,
    }
}

/// Parses a release tag with an optional `v` prefix.
///
/// # Errors
/// Returns a semantic-version parse error for a malformed tag.
pub fn parse_tag(tag: &str) -> Result<Version, semver::Error> {
    let tag = tag.trim();
    Version::parse(tag.strip_prefix('v').unwrap_or(tag))
}

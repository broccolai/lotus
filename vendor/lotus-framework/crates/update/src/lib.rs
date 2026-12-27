//! Release feeds, update policy, and verified installer staging.

pub mod activation;
mod artifact;
pub mod client;
pub mod feed;
pub mod handoff;
pub mod installer;
pub mod interactive;
pub mod package;
pub mod readiness;
mod release;
pub mod stable;
mod staging;

pub use artifact::{Artifact, ArtifactError, InvalidDigest, Sha256Digest};
pub use release::{
    Channel, Publication, Release, UpdateStatus, compare, latest, parse_tag,
};
pub use semver::Version;
pub use staging::{StageError, StageLayout};

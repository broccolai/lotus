//! HTTPS transport for release feeds, checksums, and streamed installers.

use std::io::{self, Read};
use std::time::Duration;

use lotus_framework_storage::read_bounded;
use serde::de::DeserializeOwned;
use thiserror::Error;
use ureq::{Agent, Body};

use crate::feed::{self, FeedError, GitHubRelease, StableManifest};
use crate::{Channel, InvalidDigest, Sha256Digest, Version};

const CHECKSUM_LIMIT: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Redirects {
    /// A feed and its files are served from their configured URLs.
    Reject,
    /// The release service may redirect an asset request to an HTTPS CDN.
    FollowHttps,
}

pub struct Client {
    agent: Agent,
}

#[derive(Debug, Error)]
pub enum RequestError {
    #[error(transparent)]
    Transport(#[from] ureq::Error),
    #[error("unexpected HTTP status {0}")]
    Status(u16),
    #[error("could not read the response: {0}")]
    Body(#[from] io::Error),
}

#[derive(Debug, Error)]
pub enum MetadataError {
    #[error(transparent)]
    Request(#[from] RequestError),
    #[error(transparent)]
    Feed(#[from] FeedError),
}

#[derive(Debug, Error)]
pub enum ChecksumError {
    #[error(transparent)]
    Request(#[from] RequestError),
    #[error(transparent)]
    Digest(#[from] InvalidDigest),
}

impl Client {
    /// Apply one timeout per request, including the time spent reading its body.
    pub fn new(user_agent: &str, timeout: Duration, redirects: Redirects) -> Self {
        let mut config = Agent::config_builder()
            .user_agent(user_agent.to_owned())
            .timeout_global(Some(timeout))
            .https_only(true);
        if redirects == Redirects::Reject {
            config = config.max_redirects(0);
        }
        Self {
            agent: config.build().into(),
        }
    }

    /// Read a GitHub releases API page and select the latest eligible release.
    ///
    /// # Errors
    /// Returns a request error or invalid/oversized metadata.
    pub fn github_release(
        &self,
        url: &str,
        channel: Channel,
    ) -> Result<Option<GitHubRelease>, MetadataError> {
        let response = self
            .agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .call()
            .map_err(RequestError::from)?;
        Ok(GitHubRelease::latest(
            success_body(response)?.into_reader(),
            channel,
        )?)
    }

    /// Read `latest.json` from a configured feed base URL without a trailing slash.
    ///
    /// # Errors
    /// Returns a request error or invalid/oversized metadata.
    pub fn stable_manifest(&self, base: &str) -> Result<StableManifest, MetadataError> {
        Ok(StableManifest::read(
            self.stream(&format!("{base}/latest.json"))?,
        )?)
    }

    /// Open an installer from a self-hosted feed using its trusted product prefix and
    /// a version already checked by the manifest validator.
    ///
    /// # Errors
    /// Returns a request error. The caller verifies the bytes during staging.
    pub fn stable_installer(
        &self,
        base: &str,
        product: &str,
        version: &Version,
    ) -> Result<impl Read + use<>, RequestError> {
        let name = feed::windows_x64_installer(product, version);
        self.stream(&format!("{base}/releases/{version}/{name}"))
    }

    /// Read a small checksum sidecar before opening the installer.
    ///
    /// # Errors
    /// Returns a request error, oversized body, or invalid SHA-256 checksum.
    pub fn checksum(&self, url: &str) -> Result<Sha256Digest, ChecksumError> {
        let bytes =
            read_bounded(self.stream(url)?, CHECKSUM_LIMIT).map_err(RequestError::from)?;
        Ok(Sha256Digest::from_sidecar(&bytes)?)
    }

    /// Read app-specific metadata with an explicit body size limit.
    ///
    /// # Errors
    /// Returns a request error or invalid/oversized metadata.
    pub fn json<T: DeserializeOwned>(
        &self,
        url: &str,
        limit: u64,
    ) -> Result<T, MetadataError> {
        let response = self
            .agent
            .get(url)
            .header("Accept", "application/json")
            .call()
            .map_err(RequestError::from)?;
        Ok(feed::read_json(
            success_body(response)?.into_reader(),
            limit,
        )?)
    }

    /// Open an installer body for bounded verification by `StageLayout`.
    ///
    /// # Errors
    /// Returns a request error or unsuccessful response status.
    pub fn stream(&self, url: &str) -> Result<impl Read + use<>, RequestError> {
        let response = self.agent.get(url).call()?;
        Ok(success_body(response)?.into_reader())
    }
}

fn success_body(response: ureq::http::Response<Body>) -> Result<Body, RequestError> {
    if response.status().is_success() {
        Ok(response.into_body())
    } else {
        Err(RequestError::Status(response.status().as_u16()))
    }
}

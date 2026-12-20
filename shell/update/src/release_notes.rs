use std::time::Duration;

use lotus_framework_update::{Version, parse_tag};
use serde::Deserialize;

const RELEASE_NOTES_API: &str = "https://broccol.ai/api/lotus/releases";
const RELEASE_NOTES_LIMIT: u64 = 256 * 1024;
const RELEASE_NOTES_MAX_BYTES: usize = 16 * 1024;

pub(super) fn fetch(version: &Version, github_body: &str) -> String {
    let site_body = request().and_then(|response| matching_body(response, version));
    site_body
        .as_deref()
        .and_then(|body| meaningful(body, version))
        .or_else(|| meaningful(github_body, version))
        .map(limit)
        .unwrap_or_default()
}

fn request() -> Option<ReleaseNotesResponse> {
    super::client(Duration::from_secs(3))
        .json(RELEASE_NOTES_API, RELEASE_NOTES_LIMIT)
        .ok()
}

fn matching_body(response: ReleaseNotesResponse, selected: &Version) -> Option<String> {
    let latest = response
        .latest
        .into_iter()
        .chain(response.releases)
        .find(|release| {
            release
                .version
                .as_deref()
                .and_then(|version| parse_tag(version).ok())
                .as_ref()
                == Some(selected)
        })?;
    latest.body
}

fn meaningful(body: &str, version: &Version) -> Option<String> {
    let body = body.trim();
    if body.is_empty()
        || [
            format!("release: lotus {version}"),
            format!("lotus v{version}"),
        ]
        .iter()
        .any(|placeholder| body.eq_ignore_ascii_case(placeholder))
    {
        None
    } else {
        Some(body.to_owned())
    }
}

fn limit(body: String) -> String {
    if body.len() <= RELEASE_NOTES_MAX_BYTES {
        return body;
    }
    let end = body
        .char_indices()
        .take_while(|(index, character)| {
            index.saturating_add(character.len_utf8()) <= RELEASE_NOTES_MAX_BYTES
        })
        .last()
        .map_or(0, |(index, character)| index + character.len_utf8());
    body[..end].to_owned()
}

#[derive(Deserialize)]
struct ReleaseNotesResponse {
    #[serde(default)]
    latest: Option<SiteRelease>,
    #[serde(default)]
    releases: Vec<SiteRelease>,
}

#[derive(Deserialize)]
struct SiteRelease {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    body: Option<String>,
}

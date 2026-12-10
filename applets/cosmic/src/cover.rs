// SPDX-License-Identifier: MIT

//! Asynchronous cover download: https only, redirects re-validated, 2 MiB cap, timeout.
//! Caching by URL lives in `ytm_protocol::cover::CoverCache` (owned by the app model).

use std::time::Duration;

use reqwest::redirect::Policy;
use ytm_protocol::cover::MAX_COVER_BYTES;
use ytm_protocol::snapshot::validate_cover_url;

/// Downloads a cover. `None` on any failure (invalid URL, non-image, too large, timeout...).
pub async fn fetch(url: String) -> Option<Vec<u8>> {
    // Defence in depth: the snapshot parser already validated this.
    let url = validate_cover_url(&url)?;

    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(10))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() < 3 && validate_cover_url(attempt.url().as_str()).is_some()
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .user_agent(concat!("ytm-rs-cosmic/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?;

    let mut resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(ct) = resp.headers().get(reqwest::header::CONTENT_TYPE)
        && !ct.to_str().ok()?.to_ascii_lowercase().starts_with("image/")
    {
        return None;
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_COVER_BYTES as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_COVER_BYTES {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    (!body.is_empty()).then_some(body)
}

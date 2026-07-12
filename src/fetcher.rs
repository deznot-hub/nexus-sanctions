// Copyright 2026 deznot.com
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use anyhow::{Context, Result};
use std::path::Path;
use tokio::fs;
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// Download a file from URL with retry and exponential backoff.
/// If download fails and a cached file exists at dest_path, falls back to the cached copy.
/// Saves to `dest_path`. Returns file size in bytes.
pub async fn download_file(url: &str, dest_path: &Path) -> Result<u64> {
    let mut backoff_ms = 1000u64;
    let max_retries = 3;

    for attempt in 1..=max_retries {
        match try_download(url, dest_path).await {
            Ok(size) => {
                info!("Downloaded {} ({} bytes, attempt {})", url, size, attempt);
                return Ok(size);
            }
            Err(e) => {
                warn!("Download attempt {} failed for {}: {}", attempt, url, e);
                if attempt == max_retries {
                    // Fallback: use cached file if it exists
                    if dest_path.exists() {
                        let metadata = fs::metadata(dest_path).await.ok();
                        let cached_size = metadata.map(|m| m.len()).unwrap_or(0);
                        if cached_size > 0 {
                            warn!("Using cached file {} ({} bytes) as fallback", dest_path.display(), cached_size);
                            return Ok(cached_size);
                        }
                    }
                    return Err(e).context(format!("download failed after {} attempts", max_retries));
                }
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                backoff_ms *= 2;
            }
        }
    }
    unreachable!()
}

async fn try_download(url: &str, dest_path: &Path) -> Result<u64> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(300))
        .build()?;

    let resp = client
        .get(url)
        .header("Accept", "application/xml, text/xml, */*")
        .header("Accept-Encoding", "gzip, deflate")
        .send()
        .await
        .context("HTTP request")?;

    if !resp.status().is_success() {
        anyhow::bail!("HTTP {} for {}", resp.status(), url);
    }

    let content_type = resp.headers().get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    // Check if response is gzip
    let is_gzip = content_type.contains("gzip")
        || url.ends_with(".gz")
        || resp.headers().get("content-encoding")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.contains("gzip"))
            .unwrap_or(false);

    let bytes = resp.bytes().await.context("read response body")?;

    // Ensure parent dir exists
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).await.ok();
    }

    if is_gzip {
        // Decompress gzip
        use flate2::read::GzDecoder;
        use std::io::Read;
        let mut decoder = GzDecoder::new(&bytes[..]);
        let mut decompressed = Vec::new();
        decoder.read_to_end(&mut decompressed)?;
        let mut file = fs::File::create(dest_path).await?;
        file.write_all(&decompressed).await?;
        file.flush().await?;
        Ok(decompressed.len() as u64)
    } else {
        let mut file = fs::File::create(dest_path).await?;
        file.write_all(&bytes).await?;
        file.flush().await?;
        Ok(bytes.len() as u64)
    }
}

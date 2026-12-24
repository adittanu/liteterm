//! Hosts' pictures: a planet drawn by DiceBear from the host's id alone, kept
//! on disk so it is fetched once.

use crate::app::AppHandle;
use std::time::Duration;

/// Bigger than any planet by far
const MAX_BYTES: usize = 256 * 1024;

/// The planet of this host, as SVG
pub async fn planet(app: &AppHandle, host_id: i64) -> Result<Vec<u8>, String> {
    let dir = app.cache_dir().join("planets");
    let path = dir.join(format!("{host_id}.svg"));
    if let Ok(svg) = std::fs::read(&path) {
        return Ok(svg);
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get("https://api.dicebear.com/10.x/planets/svg")
        .query(&[("tags", "animation"), ("animationVariant", "fastest:1"), ("seed", &host_id.to_string())])
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let svg = res.bytes().await.map_err(|e| e.to_string())?;
    if svg.len() > MAX_BYTES || !svg.starts_with(b"<svg") {
        return Err("Not a planet".into());
    }
    // Kept for next time; a cache that can't be written only costs a fetch
    let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, &svg));
    Ok(svg.to_vec())
}

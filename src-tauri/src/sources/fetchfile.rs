//! Downloading one library file (resumable, verified) and unpacking zips safely.
use super::PlannedFile;
use crate::download::{Advance, safe_join};
use crate::error::AppError;
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const ATTEMPTS: u32 = 4; // the first try plus 3 retries

/// Downloads `f` into `dir/<rel_path>`, resuming a leftover `.part`, verifying size and md5.
/// Network errors and md5 mismatches are retried (1 s, 2 s, 4 s).
pub async fn fetch_file(
    http: &reqwest::Client,
    f: &PlannedFile,
    dir: &Path,
    tok: &CancellationToken,
    on: &(dyn Fn(Advance) + Sync),
) -> Result<(), AppError> {
    let dest = safe_join(dir, &f.rel_path)?;
    let mut last = AppError::Other("no attempt".into());
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::select! {
                _ = tok.cancelled() => return Err(AppError::Cancelled),
                _ = tokio::time::sleep(Duration::from_secs(1 << (attempt - 1))) => {}
            }
        }
        match try_fetch(http, f, &dest, tok, on).await {
            Ok(()) => return Ok(()),
            Err(e @ (AppError::Network(_) | AppError::HashMismatch(_))) => {
                log::warn!(
                    "download of {} failed (attempt {}): {e}",
                    f.rel_path,
                    attempt + 1
                );
                last = e;
            }
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

async fn try_fetch(
    http: &reqwest::Client,
    f: &PlannedFile,
    dest: &Path,
    tok: &CancellationToken,
    on: &(dyn Fn(Advance) + Sync),
) -> Result<(), AppError> {
    use tokio::io::AsyncWriteExt;
    let net = |e: reqwest::Error| AppError::Network(e.to_string());
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let part = dest.with_file_name(format!(
        "{}.part",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let have = tokio::fs::metadata(&part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if f.size.is_some_and(|size| have >= size) {
        // The .part already holds the whole file (the app closed before it was checked): check it
        // as is; a bad one is deleted so the next attempt starts over.
        on(Advance::Skipped(have));
        return verify_and_place(f, &part, dest, true).await;
    }
    let mut req = http.get(&f.url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let resp = tokio::select! {
        _ = tok.cancelled() => return Err(AppError::Cancelled),
        r = req.send() => r.map_err(net)?,
    };
    if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // The .part is longer than the file now is: start over.
        let _ = tokio::fs::remove_file(&part).await;
        return Err(AppError::Network(format!(
            "{}: restarting the download",
            f.rel_path
        )));
    }
    let mut resp = resp.error_for_status().map_err(net)?;
    let resumed = have > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let mut out = if resumed {
        on(Advance::Skipped(have));
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .await?
    } else {
        tokio::fs::File::create(&part).await? // a 200 reply is the whole file: start over
    };
    loop {
        let chunk = tokio::select! {
            _ = tok.cancelled() => return Err(AppError::Cancelled),
            c = resp.chunk() => c.map_err(net)?,
        };
        let Some(chunk) = chunk else { break };
        out.write_all(&chunk).await?;
        on(Advance::Transferred(chunk.len() as u64));
    }
    out.flush().await?;
    drop(out);
    verify_and_place(f, &part, dest, false).await
}

/// Checks a finished `.part` (size, then md5) and renames it into place. A wrong-size file is
/// deleted when it's too long or `drop_bad` is set; a short one is otherwise kept to resume.
async fn verify_and_place(
    f: &PlannedFile,
    part: &Path,
    dest: &Path,
    drop_bad: bool,
) -> Result<(), AppError> {
    let len = tokio::fs::metadata(part).await?.len();
    if let Some(size) = f.size
        && len != size
    {
        if len > size || drop_bad {
            let _ = tokio::fs::remove_file(part).await;
        }
        return Err(AppError::Network(format!(
            "{}: got {len} of {size} bytes",
            f.rel_path
        )));
    }
    if let Some(want) = &f.md5 {
        let p = part.to_path_buf();
        let got = tokio::task::spawn_blocking(move || md5_file(&p))
            .await
            .map_err(|e| AppError::Other(e.to_string()))??;
        if !got.eq_ignore_ascii_case(want) {
            let _ = tokio::fs::remove_file(part).await;
            return Err(AppError::HashMismatch(f.rel_path.clone()));
        }
    }
    tokio::fs::rename(part, dest).await?;
    Ok(())
}

/// Extracts a downloaded zip into `dir` and deletes it. A zip that can't be read is deleted too, so
/// the next try downloads it again instead of reusing it.
pub fn extract_zip(zip_path: &Path, dir: &Path) -> Result<Vec<String>, AppError> {
    let r = unzip_into(zip_path, dir);
    if r.is_ok()
        || r.as_ref()
            .is_err_and(|e| e.to_string().contains("Broken zip"))
    {
        std::fs::remove_file(zip_path)?;
    }
    r
}

fn md5_file(p: &Path) -> Result<String, AppError> {
    use md5::{Digest, Md5};
    let mut h = Md5::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

/// Extracts every entry of the zip into `dir`; refuses (before writing anything) a zip with an
/// entry that would land outside `dir`. Returns the extracted files' paths, `/`-separated.
pub fn unzip_into(zip_path: &Path, dir: &Path) -> Result<Vec<String>, AppError> {
    let bad = |e: zip::result::ZipError| AppError::Other(format!("Broken zip: {e}"));
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip_path)?).map_err(bad)?;
    let mut names = Vec::with_capacity(z.len());
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(bad)?;
        let name = e.name().map_err(bad)?.replace('\\', "/");
        safe_join(dir, name.trim_end_matches('/'))
            .map_err(|_| AppError::Other(format!("Unsafe path in zip: {name}")))?;
        names.push((name, e.is_dir()));
    }
    let mut out = vec![];
    for (i, (name, is_dir)) in names.into_iter().enumerate() {
        let target = safe_join(dir, name.trim_end_matches('/'))?;
        if is_dir {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut e = z.by_index(i).map_err(bad)?;
        std::io::copy(&mut e, &mut std::fs::File::create(&target)?)?;
        out.push(name);
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::PlannedFile;
    use std::io::Write;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const BODY: &[u8] = b"0123456789abcdefghij";

    /// Serves BODY over HTTP on localhost; honors `Range: bytes=N-` when `honor_range`.
    async fn serve(honor_range: bool) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                    let start = req
                        .lines()
                        .find_map(|l| l.strip_prefix("range: bytes="))
                        .and_then(|r| r.trim().trim_end_matches('-').parse::<usize>().ok());
                    let (status, body) = match start {
                        Some(st) if honor_range && st >= BODY.len() => {
                            ("416 Range Not Satisfiable", &BODY[..0])
                        }
                        Some(st) if honor_range => ("206 Partial Content", &BODY[st..]),
                        _ => ("200 OK", BODY),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(head.as_bytes()).await;
                    let _ = s.write_all(body).await;
                });
            }
        });
        format!("http://{addr}/file.bin")
    }

    fn planned(url: String, md5: Option<String>) -> PlannedFile {
        PlannedFile {
            url,
            rel_path: "sub/file.bin".into(),
            size: Some(BODY.len() as u64),
            md5,
            unzip: false,
        }
    }
    fn md5_of(b: &[u8]) -> String {
        use md5::{Digest, Md5};
        hex::encode(Md5::digest(b))
    }

    #[tokio::test]
    async fn fetch_file_resumes_from_part() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/file.bin.part"), &BODY[..5]).unwrap();
        let f = planned(serve(true).await, Some(md5_of(BODY)));
        fetch_file(
            &reqwest::Client::new(),
            &f,
            d.path(),
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(d.path().join("sub/file.bin")).unwrap(), BODY);
        assert!(!d.path().join("sub/file.bin.part").exists());
    }

    #[tokio::test]
    async fn fetch_file_restarts_when_range_ignored() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/file.bin.part"), &BODY[..5]).unwrap();
        let f = planned(serve(false).await, None);
        fetch_file(
            &reqwest::Client::new(),
            &f,
            d.path(),
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(d.path().join("sub/file.bin")).unwrap(), BODY);
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_file_finishes_full_length_part() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/file.bin.part"), BODY).unwrap();
        let f = planned(serve(true).await, Some(md5_of(BODY)));
        fetch_file(
            &reqwest::Client::new(),
            &f,
            d.path(),
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(d.path().join("sub/file.bin")).unwrap(), BODY);
        assert!(!d.path().join("sub/file.bin.part").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_file_restarts_bad_full_length_part() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/file.bin.part"), vec![b'x'; BODY.len()]).unwrap();
        let f = planned(serve(true).await, Some(md5_of(BODY)));
        fetch_file(
            &reqwest::Client::new(),
            &f,
            d.path(),
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(d.path().join("sub/file.bin")).unwrap(), BODY);
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_file_restarts_after_416() {
        // no size or md5 known: a .part longer than the file gets 416 and must start over
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(
            d.path().join("sub/file.bin.part"),
            vec![b'x'; BODY.len() + 5],
        )
        .unwrap();
        let mut f = planned(serve(true).await, None);
        f.size = None;
        fetch_file(
            &reqwest::Client::new(),
            &f,
            d.path(),
            &CancellationToken::new(),
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(d.path().join("sub/file.bin")).unwrap(), BODY);
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_file_md5_mismatch_fails_and_removes_file() {
        let d = tempfile::tempdir().unwrap();
        let f = planned(serve(true).await, Some("0".repeat(32)));
        let r = fetch_file(
            &reqwest::Client::new(),
            &f,
            d.path(),
            &CancellationToken::new(),
            &|_| {},
        )
        .await;
        assert!(matches!(r, Err(AppError::HashMismatch(_))), "{r:?}");
        assert!(!d.path().join("sub/file.bin").exists());
        assert!(!d.path().join("sub/file.bin.part").exists());
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn unzip_rejects_escaping_entries() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("out");
        std::fs::create_dir_all(&dir).unwrap();
        let zp = d.path().join("a.zip");
        make_zip(&zp, &[("ok.txt", b"ok"), ("../evil.txt", b"evil")]);
        assert!(unzip_into(&zp, &dir).is_err());
        assert!(!d.path().join("evil.txt").exists());
    }

    #[test]
    fn unzip_extracts_nested_entries() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("out");
        std::fs::create_dir_all(&dir).unwrap();
        let zp = d.path().join("a.zip");
        make_zip(&zp, &[("sub/a.png", b"png"), ("b.txt", b"b")]);
        let mut got = unzip_into(&zp, &dir).unwrap();
        got.sort();
        assert_eq!(got, vec!["b.txt", "sub/a.png"]);
        assert_eq!(
            std::fs::read(dir.join("sub").join("a.png")).unwrap(),
            b"png"
        );
    }

    #[test]
    fn extract_zip_removes_a_broken_zip() {
        let d = tempfile::tempdir().unwrap();
        let zp = d.path().join("a.zip");
        std::fs::write(&zp, b"not a zip at all").unwrap();
        assert!(extract_zip(&zp, d.path()).is_err());
        assert!(
            !zp.exists(),
            "a broken zip must not be kept, or every retry skips the download"
        );
        make_zip(&zp, &[("x.txt", b"x")]);
        assert_eq!(extract_zip(&zp, d.path()).unwrap(), vec!["x.txt"]);
        assert!(!zp.exists());
    }
}

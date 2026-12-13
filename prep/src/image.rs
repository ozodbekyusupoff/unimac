//! Tahoe Recovery from Apple: download with resume, and signature check.
//! Protocol and chunklist layout: OpenCorePkg Utilities/macrecovery/macrecovery.py (BSD-3-Clause),
//! checked against osrecovery.apple.com on 2026-12-12.
use crate::{error::{Error, Result, fail}, job::{Job, log}};
use num_bigint::BigUint;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs::{self, File, OpenOptions}, hash::{BuildHasher, RandomState}, io::{Read, Write}, path::{Path, PathBuf}, time::Duration};

/// iMac20,1. Tahoe is the last release for Intel, so "latest" for this board stays on 26.x.
const BOARD: &str = "Mac-CFF7D910A743CAAF";
const SERVER: &str = "http://osrecovery.apple.com/";
const AGENT: &str = "InternetRecovery/1.0";

/// Apple's EFI ROM public key no. 1, the one that signs chunklists (macrecovery.py).
const APPLE_KEY: &str = "C3E748CAD9CD384329E10E25A91E43E1A762FF529ADE578C935BDDF9B13F2179D4855E6FC89E9E29CA12517D17DFA1EDCE0BEBF0EA7B461FFE61D94E2BDF72C196F89ACD3536B644064014DAE25A15DB6BB0852ECBD120916318D1CCDEA3C84C92ED743FC176D0BACA920D3FCF3158AFF731F88CE0623182A8ED67E650515F75745909F07D415F55FC15A35654D118C55A462D37A3ACDA08612F3F3F6571761EFCCBCC299AEE99B3A4FD6212CCFFF5EF37A2C334E871191F7E1C31960E010A54E86FA3F62E6D6905E1CD57732410A3EB0C6B4DEFDABE9F59BF1618758C751CD56CEF851D1C0EAA1C558E37AC108DA9089863D20E2E7E4BF475EC66FE6B3EFDCF";

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk { pub size: u32, pub sha256: [u8; 32] }

/// Parses a chunklist and checks Apple's RSA-2048 signature over it.
pub fn parse_chunklist(data: &[u8]) -> Result<Vec<Chunk>> {
    let bad = || Error::Message("the chunklist is damaged".into());
    let u64_at = |o: usize| data.get(o..o + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    let count = u64_at(12).filter(|c| (1..100_000).contains(c)).ok_or_else(bad)? as usize;
    let signed = 36 + count * 36;
    let header_ok = data.starts_with(b"CNKL\x24\0\0\0\x01\x01\x01") && u64_at(20) == Some(36)
        && u64_at(28) == Some(signed as u64) && data.len() == signed + 256;
    if !header_ok {
        return Err(bad());
    }
    let key = BigUint::parse_bytes(APPLE_KEY.as_bytes(), 16).unwrap();
    let plain = BigUint::from_bytes_le(&data[signed..]).modpow(&BigUint::from(65537u32), &key).to_bytes_be();
    // PKCS #1 v1.5 (RFC 8017, 9.2): 00 01 FF.. 00 DigestInfo(SHA-256) hash; the leading zero is dropped.
    let mut expected = vec![1u8];
    expected.resize(1 + 202, 0xff);
    expected.extend(b"\x00\x30\x31\x30\x0d\x06\x09\x60\x86\x48\x01\x65\x03\x04\x02\x01\x05\x00\x04\x20");
    expected.extend(Sha256::digest(&data[..signed]));
    if plain != expected {
        return fail("the chunklist is not signed by Apple");
    }
    Ok(data[36..signed].chunks_exact(36).map(|c| Chunk {
        size: u32::from_le_bytes(c[..4].try_into().unwrap()), sha256: c[4..].try_into().unwrap(),
    }).collect())
}

/// Number of leading bytes of `file` that match the chunklist.
fn verified_prefix(file: &mut File, chunks: &[Chunk], job: &Job) -> Result<u64> {
    let mut good = 0;
    let mut buf = Vec::new();
    for c in chunks {
        buf.clear();
        Read::by_ref(file).take(c.size as u64).read_to_end(&mut buf)?;
        if buf.len() != c.size as usize || Sha256::digest(&buf)[..] != c.sha256 {
            break;
        }
        good += c.size as u64;
        job.advance(c.size as u64)?;
    }
    Ok(good)
}

fn total(chunks: &[Chunk]) -> u64 {
    chunks.iter().map(|c| c.size as u64).sum()
}

pub fn verify(dmg: &Path, chunklist: &Path, job: &Job) -> Result<()> {
    let chunks = parse_chunklist(&fs::read(chunklist)?)?;
    let mut f = File::open(dmg)?;
    let size = f.metadata()?.len();
    job.start("step_verify_image", total(&chunks))?;
    if size != total(&chunks) || verified_prefix(&mut f, &chunks, job)? != size {
        return fail("the image does not match Apple's signature: it is damaged, incomplete or changed");
    }
    Ok(())
}

/// Chunklist that belongs to an image the user picked, if it is next to it.
pub fn chunklist_for(dmg: &Path) -> Option<PathBuf> {
    Some(dmg.with_extension("chunklist")).filter(|p| p.is_file())
}

/// Cheap check that a picked file is a UDIF disk image: "koly" trailer, 512 bytes from the end.
pub fn check_file(path: &Path) -> Result<u64> {
    use std::io::{Seek, SeekFrom};
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut magic = [0; 4];
    if size >= 512 {
        f.seek(SeekFrom::End(-512))?;
        f.read_exact(&mut magic)?;
    }
    if &magic != b"koly" {
        return fail("only BaseSystem.dmg is supported now: this file is not an Apple disk image");
    }
    if size >= u32::MAX as u64 {
        return fail("this image is larger than 4 GB, so it is not a Recovery image");
    }
    Ok(size)
}

fn random_hex(n: usize) -> String {
    // The server only wants unique session values, not secrets, so the hasher's random seed is enough.
    (0..n.div_ceil(16)).map(|i| format!("{:016X}", RandomState::new().hash_one(i))).collect::<String>()[..n].into()
}

struct Remote { image: (String, String), list: (String, String) }

fn query(agent: &ureq::Agent) -> Result<Remote> {
    let r = agent.get(SERVER).header("User-Agent", AGENT).call()?;
    let cookie = r.headers().get("set-cookie").and_then(|v| v.to_str().ok()).and_then(|v| v.split("; ").next())
        .filter(|c| c.starts_with("session=")).ok_or(Error::Message("Apple's server gave no session".into()))?.to_owned();
    let body = format!("cid={}\nsn=00000000000000000\nbid={BOARD}\nk={}\nfg={}\nos=latest", random_hex(16), random_hex(64), random_hex(64));
    let text = agent.post(format!("{SERVER}InstallationPayload/RecoveryImage"))
        .header("User-Agent", AGENT).header("Cookie", cookie).header("Content-Type", "text/plain")
        .send(body)?.body_mut().read_to_string()?;
    let mut map: HashMap<&str, &str> = text.lines().filter_map(|l| l.split_once(": ")).collect();
    let mut take = |k: &str| map.remove(k).map(str::to_owned).ok_or(Error::Message(format!("Apple's answer has no field {k}")));
    let remote = Remote { image: (take("AU")?, take("AT")?), list: (take("CU")?, take("CT")?) };
    for (url, _) in [&remote.image, &remote.list] {
        let host = url.split('/').nth(2).unwrap_or("");
        if !host.ends_with(".apple.com") {
            return fail(format!("unexpected download server {host}"));
        }
    }
    Ok(remote)
}

/// Where downloaded images are kept, so one download serves every drive: easy to find and to copy to another PC.
pub fn library() -> PathBuf {
    std::env::home_dir().unwrap_or_else(std::env::temp_dir).join("Downloads").join("UniMac")
}

/// A finished download in `dir`. Only the size is compared here; `obtain` checks the contents.
pub fn saved(dir: &Path) -> Option<PathBuf> {
    let dmg = dir.join("BaseSystem.dmg");
    let chunks = parse_chunklist(&fs::read(chunklist_for(&dmg)?).ok()?).ok()?;
    (dmg.metadata().ok()?.len() == total(&chunks)).then_some(dmg)
}

/// The saved image when it is intact, without any network access; otherwise downloads or repairs it.
pub fn obtain(dir: &Path, job: &Job) -> Result<PathBuf> {
    if let Some(dmg) = saved(dir) {
        match verify(&dmg, &dmg.with_extension("chunklist"), job) {
            Ok(()) => return Ok(dmg),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => log(&format!("saved image: {e}; downloading the damaged part again")),
        }
    }
    download(dir, job)
}

/// Downloads BaseSystem.dmg and its chunklist to `dir`. Everything already there and correct is kept.
fn download(dir: &Path, job: &Job) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30))).timeout_recv_response(Some(Duration::from_secs(60))).build().into();
    let get = |(url, token): &(String, String), from: u64| {
        let r = agent.get(url).header("User-Agent", AGENT).header("Cookie", format!("AssetToken={token}"));
        if from > 0 { r.header("Range", format!("bytes={from}-")) } else { r }.call()
    };
    job.start("step_download", 0)?;
    let remote = query(&agent)?;
    let list = get(&remote.list, 0)?.body_mut().read_to_vec()?;
    let chunks = parse_chunklist(&list)?;
    let size = total(&chunks);
    let (dmg, list_path) = (dir.join("BaseSystem.dmg"), dir.join("BaseSystem.chunklist"));

    job.start("step_download", size)?;
    let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&dmg)?;
    let mut good = verified_prefix(&mut f, &chunks, job)?;
    if good > 0 {
        log(&format!("resuming at {good} of {size} bytes"));
    }
    f.set_len(good)?;
    let mut failures = 0;
    while good < size {
        match fetch(&get, &remote.image, &mut f, &chunks, &mut good, job) {
            Ok(()) => {}
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => {
                failures += 1;
                log(&format!("download interrupted at {good}: {e}"));
                if failures == 5 {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_secs(2 * failures));
            }
        }
    }
    fs::write(&list_path, &list)?;
    Ok(dmg)
}

/// Streams the rest of the image. Each chunk is checked before it reaches the disk.
fn fetch(get: &impl Fn(&(String, String), u64) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
         remote: &(String, String), f: &mut File, chunks: &[Chunk], good: &mut u64, job: &Job) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    f.seek(SeekFrom::Start(*good))?;
    let mut response = get(remote, *good)?;
    if *good > 0 && response.status() != 206 {
        return fail("the server does not support resuming");
    }
    let mut body = response.body_mut().with_config().limit(u64::MAX).reader();
    let mut start = 0;
    for c in chunks {
        let skip = start < *good;
        start += c.size as u64;
        if skip {
            continue;
        }
        let mut data = vec![0; c.size as usize];
        for part in data.chunks_mut(256 * 1024) {
            body.read_exact(part)?;
            job.check()?;
        }
        if Sha256::digest(&data)[..] != c.sha256 {
            return fail("a downloaded part is damaged");
        }
        f.write_all(&data)?;
        *good = start;
        job.advance(c.size as u64)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_or_damaged_chunklists_are_rejected() {
        assert!(parse_chunklist(b"").is_err());
        assert!(parse_chunklist(b"CNKL").is_err());
        let mut list = b"CNKL\x24\0\0\0\x01\x01\x01\0".to_vec();
        for v in [1u64, 36, 72] { list.extend(v.to_le_bytes()); }
        list.extend([0; 36 + 256]);
        let e = parse_chunklist(&list).unwrap_err().to_string();
        assert!(e.contains("not signed by Apple"), "{e}");
    }

    #[test]
    fn half_finished_downloads_are_not_taken_as_saved() {
        let dir = std::env::temp_dir().join(format!("unimac-saved-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("BaseSystem.dmg"), b"part").unwrap();
        assert!(saved(&dir).is_none(), "no chunklist yet");
        fs::write(dir.join("BaseSystem.chunklist"), b"not signed").unwrap();
        assert!(saved(&dir).is_none(), "bad chunklist");
        fs::remove_dir_all(dir).unwrap();
    }

    /// Needs the network: `cargo test -- --ignored`. Checks the live protocol and Apple's signature.
    #[test]
    #[ignore]
    fn apple_serves_a_signed_chunklist() {
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        let r = query(&agent).unwrap();
        let mut list = agent.get(&r.list.0).header("User-Agent", AGENT)
            .header("Cookie", format!("AssetToken={}", r.list.1)).call().unwrap().body_mut().read_to_vec().unwrap();
        assert!(total(&parse_chunklist(&list).unwrap()) > 500_000_000);
        list[40] ^= 1;
        assert!(parse_chunklist(&list).is_err());
    }
}

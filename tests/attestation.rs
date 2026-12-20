use wowchat::game::attestation::{self, CHALLENGE_SIZE};

const IMAGE_BASE: u32 = 0x0040_0000;

/// A minimal 32-bit PE: one code section at 0x1000 holding one HIGHLOW relocation, an IAT at 0x1100.
fn tiny_pe(code_flags: u32) -> Vec<u8> {
    let mut f = vec![0u8; 0x600];
    f[0] = b'M';
    f[1] = b'Z';
    f[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    let pe = 0x80;
    f[pe..pe + 4].copy_from_slice(b"PE\0\0");
    let coff = pe + 4;
    f[coff..coff + 2].copy_from_slice(&0x14Cu16.to_le_bytes());
    f[coff + 2..coff + 4].copy_from_slice(&2u16.to_le_bytes());
    f[coff + 4..coff + 8].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    f[coff + 16..coff + 18].copy_from_slice(&0xE0u16.to_le_bytes());
    let opt = pe + 24;
    f[opt..opt + 2].copy_from_slice(&0x10Bu16.to_le_bytes());
    f[opt + 28..opt + 32].copy_from_slice(&IMAGE_BASE.to_le_bytes());
    f[opt + 56..opt + 60].copy_from_slice(&0x3000u32.to_le_bytes());
    f[opt + 60..opt + 64].copy_from_slice(&0x200u32.to_le_bytes());
    f[opt + 92..opt + 96].copy_from_slice(&16u32.to_le_bytes());
    let dir = |i: usize| opt + 96 + i * 8;
    f[dir(5)..dir(5) + 4].copy_from_slice(&0x2000u32.to_le_bytes());
    f[dir(5) + 4..dir(5) + 8].copy_from_slice(&12u32.to_le_bytes());
    f[dir(12)..dir(12) + 4].copy_from_slice(&0x1100u32.to_le_bytes());
    f[dir(12) + 4..dir(12) + 8].copy_from_slice(&8u32.to_le_bytes());
    let sec = opt + 0xE0;
    let section = |f: &mut Vec<u8>, at: usize, va: u32, raw: u32, flags: u32| {
        f[at + 8..at + 12].copy_from_slice(&0x200u32.to_le_bytes());
        f[at + 12..at + 16].copy_from_slice(&va.to_le_bytes());
        f[at + 16..at + 20].copy_from_slice(&0x200u32.to_le_bytes());
        f[at + 20..at + 24].copy_from_slice(&raw.to_le_bytes());
        f[at + 36..at + 40].copy_from_slice(&flags.to_le_bytes());
    };
    section(&mut f, sec, 0x1000, 0x200, code_flags);
    section(&mut f, sec + 40, 0x2000, 0x400, 0x4000_0040);
    for (i, b) in f[0x200..0x400].iter_mut().enumerate() {
        *b = u8::try_from(i % 251).unwrap_or(0);
    }
    f[0x210..0x214].copy_from_slice(&(IMAGE_BASE + 0x1050).to_le_bytes());
    f[0x400..0x404].copy_from_slice(&0x1000u32.to_le_bytes());
    f[0x404..0x408].copy_from_slice(&12u32.to_le_bytes());
    f[0x408..0x40A].copy_from_slice(&(0x3000u16 | 0x10).to_le_bytes());
    f
}

const CODE: u32 = 0x6000_0020;

fn challenge(purpose: u8, sequence: u32) -> Vec<u8> {
    let mut c = vec![1, purpose];
    c.extend_from_slice(&sequence.to_le_bytes());
    c.extend((0..32).map(|i| i * 3));
    c
}

#[test]
fn measures_a_tiny_image() {
    let build = attestation::load(&tiny_pe(CODE)).unwrap();
    assert_eq!(build.tag_hex().len(), 32);
}

#[test]
fn relocation_and_iat_do_not_change_the_digest_when_rebased() {
    let a = attestation::load(&tiny_pe(CODE)).unwrap();
    let mut moved = tiny_pe(CODE);
    let base = 0x1000_0000u32;
    moved[0x98 + 28..0x98 + 32].copy_from_slice(&base.to_le_bytes());
    moved[0x210..0x214].copy_from_slice(&(base + 0x1050).to_le_bytes());
    moved[0x300..0x308].copy_from_slice(&[0xFF; 8]);
    let b = attestation::load(&moved).unwrap();
    assert_eq!(a.tag_hex(), b.tag_hex());
    assert_eq!(a.digest(), b.digest(), "IAT bytes are masked");
    moved[0x220] ^= 1;
    assert_ne!(a.digest(), attestation::load(&moved).unwrap().digest());
}

#[test]
fn refuses_writable_code_and_junk() {
    assert_eq!(
        attestation::load(&tiny_pe(CODE | 0x8000_0000)).err().as_deref(),
        Some("writable executable section")
    );
    assert_eq!(
        attestation::load(b"hello").err().as_deref(),
        Some("not a PE image")
    );
    assert_eq!(
        attestation::load(&tiny_pe(CODE)[..0x300]).err().as_deref(),
        Some("section data outside the file")
    );
}

#[test]
fn answer_layout() {
    let build = attestation::load(&tiny_pe(CODE)).unwrap();
    let hwid = [(1u8, [0xAB; 32])];
    let answer = attestation::respond(&build, &challenge(1, 7), &[5; 40], &hwid).unwrap();
    assert_eq!(answer.len(), 1 + 4 + 16 + 1 + 33 + 32);
    assert_eq!(answer[0], 1);
    assert_eq!(&answer[1..5], &7u32.to_le_bytes());
    assert_eq!(answer[21], 1);
    assert_eq!(answer[22], 1);
    let again = attestation::respond(&build, &challenge(1, 7), &[5; 40], &hwid).unwrap();
    assert_eq!(answer, again);
    let other = attestation::respond(&build, &challenge(2, 7), &[5; 40], &hwid).unwrap();
    assert_ne!(answer[56..], other[56..]);
}

#[test]
fn malformed_challenges_get_no_answer() {
    let build = attestation::load(&tiny_pe(CODE)).unwrap();
    assert_eq!(challenge(1, 0).len(), CHALLENGE_SIZE);
    assert!(attestation::respond(&build, &challenge(3, 0), &[5; 40], &[]).is_none());
    assert!(attestation::respond(&build, &challenge(1, 0)[..37], &[5; 40], &[]).is_none());
    assert!(attestation::respond(&build, &challenge(1, 0), &[], &[]).is_none());
}

#[test]
fn attestation_missing_folder_is_none() {
    let dir = tempfile::tempdir().unwrap();
    assert!(attestation::load_configured(Some(dir.path())).is_none());
    assert!(attestation::load_configured(Some(&dir.path().join("nope"))).is_none());
    assert!(attestation::load_configured(None).is_none());
}

#[test]
fn folder_uses_its_newest_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("old.exe"), b"junk").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    std::fs::write(dir.path().join("new.exe"), tiny_pe(CODE)).unwrap();
    assert!(attestation::load_configured(Some(dir.path())).is_some());
}

#[test]
#[ignore = "needs WOWCHAT_ATTESTATION_FILE (the private client program)"]
fn real_client_file_is_measurable() {
    let path = std::env::var("WOWCHAT_ATTESTATION_FILE").unwrap();
    let build = attestation::load(&std::fs::read(path).unwrap()).unwrap();
    let answer = attestation::respond(&build, &challenge(1, 1), &[5; 40], &[]).unwrap();
    assert_eq!(answer.len(), 1 + 4 + 16 + 1 + 32);
}

#[test]
fn prepare_reports_an_empty_attestation_folder_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_str().unwrap().to_owned();
    let vars = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "a"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "c"),
        ("WOW_REALMLIST", "h"),
        ("WOW_REALM", "r"),
        ("WOW_VERSION", "coa"),
        ("WOW_ATTESTATION_BUILD", folder.as_str()),
    ];
    let cfg = wowchat::config::load(None, &|k| {
        vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    })
    .unwrap();
    assert!(!wowchat::game::prepare_attestation(&cfg));
}

fn answers_digest(build: &attestation::Build, count: u32) -> String {
    use sha2::{Digest as _, Sha256};
    let mut all = Sha256::new();
    for seq in 0..count {
        let mut c = vec![1, 1 + u8::from(seq % 2 == 1)];
        c.extend_from_slice(&seq.to_le_bytes());
        c.extend(Sha256::digest(seq.to_le_bytes()));
        all.update(attestation::respond(build, &c, &[5; 40], &[(1, [0xAB; 32])]).unwrap_or_default());
    }
    all.finalize().iter().fold(String::new(), |mut out, b| {
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{b:02x}"));
        out
    })
}

#[test]
fn answers_stay_byte_identical() {
    const PINNED: &str = "5052f6559822e39a462fe405278636cf4e12b00d9a0db7969cac1e3fa34d1964";
    let build = attestation::load(&tiny_pe(CODE)).unwrap();
    assert_eq!(answers_digest(&build, 64), PINNED);
    let mut moved = tiny_pe(CODE);
    let base = 0x1000_0000u32;
    moved[0x98 + 28..0x98 + 32].copy_from_slice(&base.to_le_bytes());
    moved[0x210..0x214].copy_from_slice(&(base + 0x1050).to_le_bytes());
    moved[0x300..0x308].copy_from_slice(&[0xFF; 8]);
    let rebased = attestation::load(&moved).unwrap();
    assert_eq!(
        answers_digest(&rebased, 64),
        PINNED,
        "relocations are undone in every range"
    );
}

#[test]
fn a_build_read_from_disk_answers_like_one_from_memory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("client.exe");
    std::fs::write(&path, tiny_pe(CODE)).unwrap();
    let from_disk = attestation::load_configured(Some(&path)).unwrap();
    let from_memory = attestation::load(&tiny_pe(CODE)).unwrap();
    assert_eq!(answers_digest(&from_disk, 64), answers_digest(&from_memory, 64));
}

#[test]
#[ignore = "needs WOWCHAT_ATTESTATION_FILE (the private client program)"]
fn real_client_answers_digest() {
    let path = std::env::var("WOWCHAT_ATTESTATION_FILE").unwrap();
    let build = attestation::load_configured(Some(std::path::Path::new(&path))).unwrap();
    println!("ANSWERS {}", answers_digest(&build, 200));
}

#[test]
fn a_client_file_replaced_while_running_gets_no_answer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("client.exe");
    std::fs::write(&path, tiny_pe(CODE)).unwrap();
    let build = attestation::load_configured(Some(&path)).unwrap();
    assert_eq!(build.check_client(), Ok(()));
    let mut newer = tiny_pe(CODE);
    newer[0x220] ^= 1;
    std::fs::write(&path, newer).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(build.check_client().is_err(), "same size, newer file");
    assert!(attestation::respond(&build, &challenge(1, 1), &[5; 40], &[]).is_none());
}

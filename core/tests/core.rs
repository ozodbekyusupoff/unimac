use std::{fs, path::Path};
use unimac_core::{acpi, apfs, cpuid::{self, Cpu}, hfsplus::{Hfs, Volume}, report::*, rules::*, smbios, udif};

fn repo(p: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p)
}
fn rules() -> RuleSet {
    let mut files: Vec<_> = fs::read_dir(repo("rules")).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml")).collect();
    files.sort();
    let texts: Vec<_> = files.iter().map(|p| fs::read_to_string(p).unwrap()).collect();
    RuleSet::parse(texts.iter().map(String::as_str)).unwrap()
}

/// Synthetic computer: CPU signature, AVX2 or not, and PCI devices as (vendor, device, class).
fn pc(vendor: &str, sig: u32, avx2: bool, pci: &[(u16, u16, u32)]) -> Report {
    let w = |i: usize| u32::from_le_bytes(vendor.as_bytes()[i..i + 4].try_into().unwrap());
    let leaf = |leaf, eax, ebx, ecx, edx| CpuidLeaf { leaf, subleaf: 0, eax, ebx, ecx, edx };
    Report {
        format: FORMAT,
        firmware: Firmware { uefi: true, secure_boot: Some(false), ..Default::default() },
        cpuid: vec![
            leaf(0, 0x16, w(0), w(8), w(4)), leaf(1, sig, 0, 1 << 20, 0),
            leaf(7, 0, (avx2 as u32) << 5, 0, 0), leaf(0x8000_0001, 0, 0, 0, 1 << 20 | 1 << 29),
        ],
        memory_mib: 16384,
        pci: pci.iter().map(|&(vendor, device, class)| PciDevice { vendor, device, class, ..Default::default() }).collect(),
        ..Default::default()
    }
}
const INTEL: &str = "GenuineIntel";
const GTX1060: (u16, u16, u32) = (0x10de, 0x1c03, 0x030000);
const RX580: (u16, u16, u32) = (0x1002, 0x67df, 0x030000);

#[test]
fn levels_follow_the_support_table() {
    let cases = [
        ("i7-8700, UHD 630", pc(INTEL, 0x906ea, true, &[(0x8086, 0x3e92, 0x030000)]), Level::A),
        ("i7-8700, UHD 630 + GTX 1060", pc(INTEL, 0x906ea, true, &[(0x8086, 0x3e92, 0x030000), GTX1060]), Level::A),
        ("i5-9400F, GTX 1060", pc(INTEL, 0x906ea, true, &[GTX1060]), Level::D),
        ("Ryzen 3600, RX 580", pc("AuthenticAMD", 0x870f10, true, &[RX580]), Level::B),
        ("i5-12400F, RX 580", pc(INTEL, 0x90672, true, &[RX580]), Level::B),
        ("i5-12400, UHD 730", pc(INTEL, 0x90672, true, &[(0x8086, 0x4692, 0x030000)]), Level::D),
        ("i5-6500, HD 530", pc(INTEL, 0x506e3, true, &[(0x8086, 0x1912, 0x030000)]), Level::C),
        ("i5-6500, RX 580", pc(INTEL, 0x506e3, true, &[RX580]), Level::A),
        ("i5-3470, HD 2500", pc(INTEL, 0x306a9, false, &[(0x8086, 0x0152, 0x030000)]), Level::E),
        ("no graphics", pc(INTEL, 0x906ea, true, &[]), Level::D),
    ];
    let rules = rules();
    for (name, report, level) in cases {
        assert_eq!(rules.evaluate(&report).level, level, "{name}");
    }
}

#[test]
fn manual_steps_and_requirements() {
    let mut r = pc(INTEL, 0x906ea, true, &[(0x8086, 0x3e92, 0x030000), (0x8086, 0x467f, 0x010400)]);
    r.firmware.secure_boot = Some(true);
    let v = rules().evaluate(&r);
    assert_eq!(v.steps.len(), 2, "{:?}", v.steps);
    assert!(v.requirements.iter().all(|r| r.1 != Some(false)));

    r.firmware.uefi = false;
    r.memory_mib = 4096;
    let v = rules().evaluate(&r);
    assert_eq!(v.level, Level::Unsupported);
    assert_eq!(v.requirements.iter().filter(|r| r.1 == Some(false)).count(), 2);
}

#[test]
fn bad_rules_are_rejected() {
    let rule = |extra: &str| format!("[[rule]]\nid='x'\ncomponent='audio'\nstatus='works'\nnote=''\nsource=''\n{extra}");
    let parse = |s: &str| RuleSet::parse([s]);
    assert!(parse(&rule("")).is_ok());
    for bad in ["when={pci=['8086:XYZ']}", "when={class=['3G']}", "when={cpu_lacks=['avx9']}", "wehn={}",
                "actions={properties={a='123'}}"] {
        assert!(parse(&rule(bad)).is_err(), "{bad}");
    }
    assert!(parse(&rule("").replace("audio", "gpu")).is_err(), "gpu rule without a level");
    assert!(RuleSet::parse([rule("").as_str(), rule("").as_str()]).is_err(), "duplicate id");
}

#[test]
fn cpuid_decodes_family_and_model() {
    let cpu = |v, s| Cpu::decode(&pc(v, s, true, &[]).cpuid);
    let c = cpu(INTEL, 0x906ea);
    assert_eq!((c.vendor.as_str(), c.family, c.model, c.stepping), (INTEL, 6, 0x9e, 10));
    let c = cpu("AuthenticAMD", 0x870f10);
    assert_eq!((c.family, c.model), (0x17, 0x71));
    // A processor without extended leaves must not be asked for them.
    let leaves = cpuid::collect(|l, _| if l == 0 { [1, 0, 0, 0] } else { [0; 4] });
    assert_eq!(leaves.iter().map(|l| l.leaf).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn smbios_board_and_memory() {
    let mut t = vec![1, 8, 0, 0, 1, 2, 0, 3];
    t.extend(b"ACME\0Box\0SERIAL123\0\0");
    t.extend([3, 6, 0, 0, 0, 0x8a, 0, 0]);
    let mut dimm = vec![0u8; 0x20];
    (dimm[0], dimm[1]) = (17, 0x20);
    dimm[0x0c..0x0e].copy_from_slice(&0x7fffu16.to_le_bytes());
    dimm[0x1c..0x20].copy_from_slice(&32768u32.to_le_bytes());
    t.extend(dimm);
    t.extend([0, 0, 127, 4, 0, 0, 0, 0]);
    let (b, mem) = smbios::parse(&t);
    assert_eq!((b.system_vendor.as_str(), b.system_product.as_str(), mem), ("ACME", "Box", 32768));
    assert!(b.is_laptop());
    assert!(!format!("{b:?}").contains("SERIAL"));
    for n in 0..t.len() {
        smbios::parse(&t[..n]); // truncated tables must not panic
        smbios::present(&t[..n], &smbios::LAPTOP);
    }
    let (mac, count) = smbios::present(&t, &smbios::LAPTOP);
    let (b, mem) = smbios::parse(&mac);
    assert_eq!((b.system_vendor.as_str(), b.system_product.as_str(), mem, count), ("Apple Inc.", "MacBookPro16,1", 32768, 5));
    assert!(b.is_laptop());
}

#[test]
fn acpi_header_and_root_table() {
    let mut x = b"XSDT\x34\0\0\0\x01\0ACME  TABLE   ".to_vec();
    x.resize(36, 0);
    x.extend(0x1234_5678_9abcu64.to_le_bytes());
    x.extend(0u64.to_le_bytes());
    x[9] = 0u8.wrapping_sub(x.iter().fold(0, |a: u8, b| a.wrapping_add(*b)));
    let d = acpi::describe(&x).unwrap();
    assert!(d.checksum_ok);
    assert_eq!((d.signature.as_str(), d.oem_id.as_str(), d.length), ("XSDT", "ACME", 52));
    assert_eq!(acpi::root_entries(&x), [0x1234_5678_9abc]);
    assert!(acpi::describe(&x[..40]).is_none());
    assert!(acpi::is_private("MSDM"));
}

/// Every report brought from real hardware must load and evaluate.
#[test]
fn saved_probes_are_readable() {
    let rules = rules();
    // tools/qemu-test.sh points this at a report made in QEMU, which must exist.
    let from_qemu = std::env::var_os("UNIMAC_REPORTS").map(std::path::PathBuf::from);
    if let Some(d) = &from_qemu {
        assert!(d.join("001/report.json").exists());
    }
    for dir in fs::read_dir(from_qemu.unwrap_or(repo("probes"))).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()) {
        let text = fs::read_to_string(dir.join("report.json")).unwrap();
        let r = Report::from_json(&text).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        assert!(!r.cpu().vendor.is_empty(), "{}", dir.display());
        assert!(!rules.evaluate(&r).findings.is_empty(), "{}", dir.display());
        assert_eq!(Report::from_json(&r.to_json()).unwrap(), r);
    }
}

#[test]
fn apfs_jumpstart_record() {
    let seal = |b: &mut Vec<u8>| { let c = apfs::checksum(b); b[..8].copy_from_slice(&c.to_le_bytes()); };
    let mut sb = vec![7u8; 4096];
    sb[32..36].copy_from_slice(b"NXSB");
    sb[36..40].copy_from_slice(&4096u32.to_le_bytes());
    sb[1272..1280].copy_from_slice(&99u64.to_le_bytes());
    assert_eq!((apfs::block_size(&sb), apfs::jumpstart(&sb)), (Some(4096), None), "bad checksum");
    seal(&mut sb);
    assert_eq!(apfs::jumpstart(&sb), Some(99));

    let mut js = vec![0u8; 4096];
    js[32..36].copy_from_slice(b"JSDR");
    for (o, v) in [(36, 1u32), (40, 5000), (44, 2)] { js[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
    for (o, v) in [(176, 10u64), (184, 1), (192, 20), (200, 1)] { js[o..o + 8].copy_from_slice(&v.to_le_bytes()); }
    seal(&mut js);
    assert_eq!(apfs::driver(&js), Some((5000, vec![(10, 1), (20, 1)])));
    // Extents shorter than the file, and an extent count past the end of the block.
    for (o, v) in [(40, 9000u32), (44, u32::MAX)] {
        let mut bad = js.clone();
        bad[o..o + 4].copy_from_slice(&v.to_le_bytes());
        seal(&mut bad);
        assert_eq!(apfs::driver(&bad), None);
    }
}

/// Intel 10th generation laptop with a GTX 1650: the Intel graphics decide, with laptop settings.
#[test]
fn laptops_use_intel_graphics_and_their_own_settings() {
    let mut r = pc("GenuineIntel", 0x000a0652, true, &[(0x8086, 0x9bc4, 0x030000), (0x10de, 0x1f91, 0x030000)]);
    let gpu = |r: &Report| rules().evaluate(r).findings.into_iter().filter(|f| f.component == Component::Gpu).map(|f| f.rule).collect::<Vec<_>>();
    assert_eq!(gpu(&r), ["gpu-intel-cfl", "gpu-nvidia"]);
    r.board.chassis = 10;
    assert_eq!(gpu(&r), ["gpu-intel-cfl-laptop", "gpu-nvidia-laptop"]);
    let v = rules().evaluate(&r);
    assert_eq!(v.level, Level::A);
    assert!(v.findings.iter().any(|f| f.component == Component::Laptop));
}

/// Reads a real image: UNIMAC_DMG=path cargo test -p unimac-core -- --ignored
#[test]
#[ignore]
fn real_disk_image_is_complete() {
    let file = fs::read(std::env::var("UNIMAC_DMG").unwrap()).unwrap();
    let len = file.len() as u64;
    let t = udif::trailer(&file[file.len() - udif::TRAILER..], len).unwrap();
    let xml = std::str::from_utf8(&file[t.xml as usize..][..t.xml_len]).unwrap();
    let chunks = udif::chunks(xml, &t, len).unwrap();
    println!("{} sectors, {} chunks, largest {:?}", t.sectors, chunks.len(), chunks.iter().map(|c| c.sectors).max());
}

#[test]
fn disk_image_tables_are_checked() {
    let be = |b: &mut Vec<u8>, o: usize, v: u64| b[o..o + 8].copy_from_slice(&v.to_be_bytes());
    let mut k = vec![0u8; 512];
    k[..4].copy_from_slice(b"koly");
    for (o, v) in [(216, 100), (224, 50), (492, 3)] { be(&mut k, o, v); }
    let t = udif::trailer(&k, 1000).unwrap();
    assert_eq!(udif::trailer(&k, 120), None, "property list past the end of the file");

    // Two chunks: two zero sectors, then one raw sector at offset 40 of the file.
    let table = |raw_len: u64| {
        let mut m = vec![0u8; 204 + 80];
        m[..4].copy_from_slice(b"mish");
        m[203] = 2;
        be(&mut m, 204 + 16, 2);
        m[247] = 1;
        for (o, v) in [(244 + 8, 2), (244 + 16, 1), (244 + 24, 40), (244 + 32, raw_len)] { be(&mut m, o, v); }
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let text: String = m.chunks(3).flat_map(|c| {
            let n = c.iter().chain([&0, &0]).take(3).fold(0u32, |a, b| a << 8 | *b as u32);
            (0..4).map(move |i| if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
        }).collect();
        format!("<key>blkx</key><array><dict><data>\n{text}\n</data></dict></array>")
    };
    let c = udif::chunks(&table(512), &t, 1000).unwrap();
    assert_eq!((c.len(), c[1].offset, c[1].kind), (2, 40, udif::Kind::Raw));
    assert!(udif::chunks(&table(500), &t, 1000).is_none(), "raw chunk of the wrong size");
    assert!(udif::chunks(&table(512), &t, 300).is_none(), "data past the end of the file");
}

struct Slice(Vec<u8>);
impl Volume for Slice {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Option<()> {
        buf.copy_from_slice(self.0.get(offset as usize..)?.get(..buf.len())?);
        Some(())
    }
}

/// Smallest possible volume: 512-byte blocks, a catalog with a header node and one leaf.
#[test]
fn hfsplus_reads_files_and_survives_damage() {
    let mut v = vec![0u8; 512 * 20];
    let put = |v: &mut Vec<u8>, o: usize, b: &[u8]| v[o..o + b.len()].copy_from_slice(b);
    let h = 1024;
    put(&mut v, h, b"H+");
    for (o, x) in [(40, 512u32), (44, 20), (272 + 4, 1024), (272 + 16, 4), (272 + 20, 2)] { put(&mut v, h + o, &x.to_be_bytes()); }
    let (head, leaf) = (4 * 512, 5 * 512);
    put(&mut v, head + 16, &1u32.to_be_bytes());
    put(&mut v, head + 32, &512u16.to_be_bytes());
    // One file "a.txt" in the root: 5 bytes in block 10.
    put(&mut v, leaf + 8, &[0xff]);
    put(&mut v, leaf + 10, &1u16.to_be_bytes());
    let name: Vec<u8> = "a.txt".encode_utf16().flat_map(u16::to_be_bytes).collect();
    put(&mut v, leaf + 14, &16u16.to_be_bytes());
    put(&mut v, leaf + 16, &2u32.to_be_bytes());
    put(&mut v, leaf + 20, &5u16.to_be_bytes());
    put(&mut v, leaf + 22, &name);
    let rec = leaf + 14 + 18;
    put(&mut v, rec, &2u16.to_be_bytes());
    for (o, x) in [(8, 20u32), (88 + 4, 5), (88 + 16, 10), (88 + 20, 1)] { put(&mut v, rec + o, &x.to_be_bytes()); }
    put(&mut v, leaf + 510, &14u16.to_be_bytes());
    put(&mut v, leaf + 508, &(14u16 + 18 + 248).to_be_bytes());
    put(&mut v, 5120, b"hello");

    let mut fs = Hfs::open(Slice(v.clone())).unwrap();
    let e = fs.lookup("\\A.TXT").unwrap();
    let mut buf = [0; 9];
    assert_eq!((fs.read(&e.data, 0, &mut buf), &buf[..5]), (Some(5), &b"hello"[..]));
    assert_eq!(fs.read(&e.data, 5, &mut buf), Some(0));
    assert!(fs.lookup("\\b").is_none() && fs.lookup("\\a.txt\\b").is_none());

    // Any damaged byte may give an error, but never a panic or an endless loop.
    for i in (1024..1536).chain(head..head + 512).chain(leaf..leaf + 512) {
        for x in [0x00, 0x7f, 0xff] {
            let mut bad = v.clone();
            bad[i] = x;
            if let Some(mut fs) = Hfs::open(Slice(bad)) && let Some(e) = fs.lookup("\\a.txt") {
                let _ = fs.read(&e.data, 0, &mut buf);
            }
        }
    }
}

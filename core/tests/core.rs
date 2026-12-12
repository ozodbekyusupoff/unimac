use std::{fs, path::Path};
use unimac_core::{acpi, apfs, cpuid::{self, Cpu}, report::*, rules::*, smbios};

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
    }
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

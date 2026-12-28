//! Puts the icon, the manifest and the version information into the .exe. Written by hand as one COFF object, so that neither the GNU nor
//! the Microsoft tools need a resource compiler.
use std::path::PathBuf;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness></windowsSettings></application>
<dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") == "windows" && var("CARGO_CFG_TARGET_ENV") == "msvc" {
        // The libraries we need are looked for in System32 only, not beside the program first: a version.dll that somebody
        // has put into the downloads folder would get administrator rights from us. (Windows 10 1607 and later.)
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    // The kind of machine, and its name for "address relative to the start of the program".
    let machine: (u16, u16) = match var("CARGO_CFG_TARGET_ARCH").as_str() {
        _ if var("CARGO_CFG_TARGET_OS") != "windows" => return,
        "x86_64" => (0x8664, 3),
        "aarch64" => (0xAA64, 2),
        other => panic!("no icon and no version information for {other}"),
    };
    let ico = std::fs::read("assets/icon.ico").expect("assets/icon.ico");
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
    let count = ico[4] as usize;
    // An icon group is the file's directory with the 4-byte file offset replaced by a 2-byte picture number.
    let mut group = ico[..6].to_vec();
    let mut pictures = Vec::new();
    for i in 0..count {
        let e = 6 + 16 * i;
        group.extend(&ico[e..e + 12]);
        group.extend((i as u16 + 1).to_le_bytes());
        pictures.push((i as u32 + 1, ico[u32_at(e + 12)..][..u32_at(e + 8)].to_vec()));
    }
    // Resource types in ascending order: 3 picture, 14 icon group, 16 version, 24 manifest.
    let types = [(3, pictures), (14, vec![(1, group)]), (16, vec![(1, version(&var("CARGO_PKG_VERSION")))]), (24, vec![(1, MANIFEST.as_bytes().to_vec())])];
    let out = PathBuf::from(var("OUT_DIR")).join("resources.obj");
    std::fs::write(&out, object(machine, &types)).expect("resources.obj");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// What Explorer (Properties, Details), the Task Manager and Windows' question for administrator rights show about the file.
fn version(v: &str) -> Vec<u8> {
    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }
    /// Length, length of the value, 1 = text, key, value, then what belongs below it; everything begins at a multiple of 4.
    fn block(key: &str, text: bool, value: &[u8], below: &[Vec<u8>]) -> Vec<u8> {
        let mut b = [&[0; 6][..], &wide(key)].concat();
        for part in std::iter::once(value).chain(below.iter().map(|x| &x[..])) {
            b.resize(b.len().next_multiple_of(4), 0);
            b.extend(part);
        }
        let head = [b.len(), value.len() / if text { 2 } else { 1 }, text as usize];
        b[..6].copy_from_slice(&head.map(|n| (n as u16).to_le_bytes()).concat());
        b
    }
    let n: Vec<u32> = v.split(['.', '-', '+']).take(3).map(|n| n.parse().unwrap_or(0)).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    // VS_FIXEDFILEINFO: mark, structure 1.0, file and product version, flags, Windows NT, a program
    let fixed = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0].map(u32::to_le_bytes).concat();
    let texts = [
        ("CompanyName", "Hitchhound (open source)"),
        ("FileDescription", "Hitchhound"),
        ("FileVersion", v),
        ("InternalName", "hitchhound"),
        ("LegalCopyright", "MIT License, github.com/mxuende/hitchhound"),
        ("OriginalFilename", "hitchhound.exe"),
        ("ProductName", "Hitchhound"),
        ("ProductVersion", v),
    ];
    let texts: Vec<_> = texts.iter().map(|(k, t)| block(k, true, &wide(t), &[])).collect();
    // American English, UTF-16
    let texts = block("StringFileInfo", true, &[], &[block("040904B0", true, &[], &texts)]);
    let language = block("VarFileInfo", true, &[], &[block("Translation", false, &[0x09, 0x04, 0xB0, 0x04], &[])]);
    block("VS_VERSION_INFO", false, &fixed, &[texts, language])
}

/// Three levels of directories (type, number, language), then data entries whose addresses the linker fills in.
fn object((machine, address): (u16, u16), types: &[(u32, Vec<(u32, Vec<u8>)>)]) -> Vec<u8> {
    let table = |n: usize| [&[0u8; 12][..], &0u16.to_le_bytes(), &(n as u16).to_le_bytes()].concat();
    let items: Vec<&Vec<u8>> = types.iter().flat_map(|t| t.1.iter().map(|x| &x.1)).collect();
    let names_at = 16 + 8 * types.len();
    let langs_at = names_at + types.iter().map(|t| 16 + 8 * t.1.len()).sum::<usize>();
    let entries_at = langs_at + 24 * items.len();
    const SUB: u32 = 0x8000_0000;
    let (mut root, mut names, mut langs, mut entries, mut data, mut fix) = (table(types.len()), vec![], vec![], vec![], vec![], vec![]);
    let mut n = 0;
    for (kind, list) in types {
        root.extend([*kind, SUB | (names_at + names.len()) as u32].map(u32::to_le_bytes).concat());
        names.extend(table(list.len()));
        for (id, bytes) in list {
            names.extend([*id, SUB | (langs_at + langs.len()) as u32].map(u32::to_le_bytes).concat());
            langs.extend(table(1));
            langs.extend([1033, (entries_at + 16 * n) as u32].map(u32::to_le_bytes).concat());
            fix.push((entries_at + 16 * n) as u32);
            entries.extend([data.len() as u32, bytes.len() as u32, 0, 0].map(u32::to_le_bytes).concat());
            data.extend(bytes);
            data.resize(data.len().next_multiple_of(8), 0);
            n += 1;
        }
    }
    let tree = [root, names, langs, entries].concat();
    let tree_at = 20 + 2 * 40;
    let fix_at = tree_at + tree.len();
    let data_at = fix_at + 10 * fix.len();
    let symbols_at = data_at + data.len();
    let mut o = Vec::new();
    // File header: two sections, one symbol.
    o.extend([machine, 2].map(u16::to_le_bytes).concat());
    o.extend([0u32, symbols_at as u32, 1, 0].map(u32::to_le_bytes).concat());
    for (name, size, at, fix_at, fixes) in [(b".rsrc$01", tree.len(), tree_at, fix_at, fix.len()), (b".rsrc$02", data.len(), data_at, 0, 0)] {
        o.extend(name);
        o.extend([0u32, 0, size as u32, at as u32, fix_at as u32, 0].map(u32::to_le_bytes).concat());
        o.extend((fixes as u16).to_le_bytes());
        o.extend(0u16.to_le_bytes());
        o.extend(0x4030_0040u32.to_le_bytes()); // readable data, aligned to 4
    }
    o.extend(tree);
    for f in fix {
        o.extend(f.to_le_bytes());
        o.extend(0u32.to_le_bytes()); // symbol 0
        o.extend(address.to_le_bytes());
    }
    o.extend(data);
    // The symbol: start of the second section. Then an empty string table.
    o.extend(b".rsrc$02");
    o.extend([0u32.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 0u16.to_le_bytes().to_vec(), vec![3, 0]].concat());
    o.extend(4u32.to_le_bytes());
    o
}

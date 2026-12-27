//! "Never goes online" is a promise. Whoever wants to go online on Windows needs one of these libraries, so their names
//! must not stand anywhere in the program: neither as an import nor as a text to load them later.
//! Tests the program just built; HITCHHOUND_EXE names another one (for a program built for Windows on Linux).

const ONLINE: [&str; 12] =
    ["ws2_32", "wsock32", "mswsock", "winhttp", "wininet", "webio", "urlmon", "dnsapi", "iphlpapi", "httpapi", "msxml", "qmgr"];

fn contains(file: &[u8], name: &str) -> bool {
    let wide: Vec<u8> = name.bytes().flat_map(|b| [b, 0]).collect();
    [name.as_bytes(), &wide].iter().any(|n| file.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n)))
}

#[test]
fn it_cannot_go_online() {
    let other = std::env::var("HITCHHOUND_EXE").ok();
    if other.is_none() && !cfg!(windows) {
        return; // on Linux only an empty program of that name is built
    }
    let exe = other.unwrap_or(env!("CARGO_BIN_EXE_lagcam").into());
    let file = std::fs::read(&exe).unwrap();
    assert!(contains(&file, "kernel32") && contains(&file, "analyze"), "this is not the program: {exe}");
    let found: Vec<_> = ONLINE.into_iter().filter(|n| contains(&file, n)).collect();
    assert!(found.is_empty(), "{exe} knows how to go online: {found:?}");
}

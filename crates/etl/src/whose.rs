//! Whose file is it that a program has loaded? Only what is certain gets an answer: a wrong one would accuse the innocent.
use lagcam_core::model::PartOf;

/// What Windows says about a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// It belongs to Windows' own installer.
    pub by_windows: bool,
    /// The maker, as written in the file. Empty = it does not say.
    pub company: String,
}

/// Parts that a program brings along or relies on although they lie elsewhere: whoever uses them asked for them.
const RUNTIMES: [&str; 14] =
    ["jvm.", "java.", "python", "node.", "mono", "qt5", "qt6", "libcef.", "libcrypto", "libssl", "libeay", "ssleay", "v8", "coreclr."];
/// The part of a graphics driver that runs inside every program. It waits because the program draws.
const GRAPHICS: [&str; 6] = ["nv", "ati", "amd", "ig", "intel", "vulkan"];

/// Windows' own drawing. Overlays put themselves right in front of it, and then look like somebody who waits.
const DRAWING: [&str; 5] = ["dxgi.", "d3d", "opengl32.", "vulkan-1.", "dcomp."];

fn folder(path: &str) -> &str {
    path.rsplit_once('\\').map_or("", |p| p.0)
}

fn below(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|r| r.starts_with('\\'))
}

/// A folder where the programs of many makers lie side by side, such as "C:\Program Files". `path` in small letters.
fn shared_by_many(path: &str) -> bool {
    let parts: Vec<&str> = path.split('\\').skip(1).collect();
    matches!(
        parts[..],
        [] | ["program files" | "program files (x86)" | "programdata" | "users"]
            | ["program files" | "program files (x86)", "common files" | "windowsapps"]
            | ["users", _]
            | ["users", _, "appdata"]
            | ["users", _, "appdata", "local" | "roaming" | "locallow"]
            | ["users", _, "appdata", "local", "programs"]
    )
}

/// Where people put all kinds of things.
fn heap(path: &str) -> bool {
    shared_by_many(path) || matches!(path.rsplit('\\').next(), Some("downloads" | "desktop" | "documents" | "temp" | "tmp"))
}

/// The folder in which both lie.
fn trunk(a: &str, b: &str) -> String {
    a.split('\\').zip(b.split('\\')).take_while(|x| x.0 == x.1).map(|x| x.0).collect::<Vec<_>>().join("\\")
}

/// Have two programs nothing to do with each other? If the same file of a third one is loaded in both, somebody puts it
/// into every program. Doubtful = yes. The makers are asked only if the paths do not say enough.
pub fn strangers(a: &str, b: &str, windows: &str, facts: &mut dyn FnMut(&str) -> Option<Facts>) -> bool {
    let [x, y, w] = [a, b, windows].map(str::to_lowercase);
    if x == y {
        return false;
    }
    let trunk = trunk(folder(&x), folder(&y));
    if below(&x, &w) || below(&y, &w) || shared_by_many(&trunk) || heap(&trunk) {
        // Windows consists of many programs, and Microsoft makes many that have nothing in common.
        let [x, y] = [a, b].map(|p| facts(p).map_or(String::new(), |f| f.company.trim().to_lowercase()));
        return x.is_empty() || x != y || x.starts_with("microsoft");
    }
    false
}

/// `file` is loaded in the program `exe`; `windows` is Windows' folder. Whole paths with drive letters.
/// `None`: not certain. `facts` is asked only if the paths do not say enough; if it does not know, nobody is certain.
pub fn whose(file: &str, exe: &str, windows: &str, facts: &mut dyn FnMut(&str) -> Option<Facts>) -> Option<PartOf> {
    let [f, e, w] = [file, exe, windows].map(str::to_lowercase);
    let drive = |p: &str| p.as_bytes().get(1..3) == Some(b":\\");
    if !drive(&f) || !drive(&e) || !drive(&w) {
        return None; // on the network, or on a disk without a letter
    }
    if f == e {
        return Some(PartOf::TheProgram);
    }
    let name = f.rsplit('\\').next().unwrap_or("");
    let home = folder(&e);
    if !below(&e, &w) {
        if folder(&f) == home || below(&f, home) && !heap(home) {
            return Some(PartOf::TheProgram);
        }
        // Two branches of the same tree, such as "bin" and "lib": probably one product, perhaps not.
        if !shared_by_many(&trunk(home, folder(&f))) {
            return None;
        }
    }
    if below(&f, &w) && DRAWING.iter().any(|d| name.starts_with(d)) {
        return None;
    }
    let about = facts(file)?;
    if about.by_windows {
        return Some(PartOf::Windows);
    }
    let company = about.company.trim().to_lowercase();
    let microsoft = company.starts_with("microsoft");
    if below(&f, &w) {
        let system = [format!("{w}\\system32"), format!("{w}\\syswow64")];
        return if microsoft {
            Some(PartOf::Windows) // brought later by an installer, such as the libraries of Visual C++
        } else if below(&e, &w) && folder(&f) == home && !system.iter().any(|s| s == home) && home != w {
            Some(PartOf::TheProgram)
        } else if below(&f, &format!("{w}\\system32\\driverstore")) || system.iter().any(|s| s == folder(&f)) && GRAPHICS.iter().any(|g| name.starts_with(g)) {
            None
        } else if ["assembly", "microsoft.net", "winsxs"].iter().any(|d| below(&f, &format!("{w}\\{d}"))) {
            None // .NET keeps the parts of all programs there
        } else {
            Some(PartOf::Others)
        };
    }
    let packages = f.split('\\').nth(2) == Some("windowsapps");
    let of_a_language = [".pyd", ".node"].iter().any(|x| name.ends_with(x));
    if packages || of_a_language || RUNTIMES.iter().any(|r| name.starts_with(r)) {
        return None;
    }
    if !below(&e, &w) && !company.is_empty() && (microsoft || company == facts(exe)?.company.trim().to_lowercase()) {
        return None; // the same maker, or a library of Microsoft's that anybody may use
    }
    Some(PartOf::Others)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PartOf::*;

    #[test]
    fn programs_that_have_nothing_in_common() {
        let mut facts = |f: &str| (!f.contains("unread")).then(|| Facts {
            by_windows: false,
            company: [("WINWORD.EXE", "Microsoft Corporation"), ("Teams.exe", "Microsoft Corporation"), ("notepad.exe", "Microsoft Corporation"), ("explorer.exe", "Microsoft Corporation")]
                .into_iter()
                .chain([("Acrobat.exe", "Adobe Systems"), ("Photoshop.exe", "adobe systems ")])
                .find(|m| f.ends_with(m.0))
                .map_or(String::new(), |m| m.1.into()),
        });
        let office = r"C:\Program Files\Microsoft Office\root\Office16\";
        for (a, b, right) in [
            (r"C:\Tool\tool.exe", r"c:\tool\TOOL.exe", false),
            (r"C:\Tool\tool.exe", r"C:\Tool\bin\helper.exe", false),
            (r"C:\Program Files\Tool\a\tool.exe", r"C:\Program Files\Tool\b\helper.exe", false),
            (&format!("{office}WINWORD.EXE"), &format!("{office}EXCEL.EXE"), false),
            (r"C:\Program Files\Adobe\Acrobat\Acrobat.exe", r"D:\Photoshop\Photoshop.exe", false),
            (r"C:\Program Files\Tool\tool.exe", r"C:\Program Files\Other\other.exe", true),
            (r"C:\Tool\tool.exe", r"D:\Tool\tool.exe", true),
            (&format!("{office}WINWORD.EXE"), r"C:\Program Files\Teams\Teams.exe", true),
            (r"C:\Windows\System32\notepad.exe", r"C:\Windows\explorer.exe", true),
            (r"C:\Windows\System32\notepad.exe", r"C:\Windows\System32\svchost.exe", true),
            (r"C:\Windows\System32\notepad.exe", r"C:\Windows\System32\notepad.exe", false),
            (r"C:\Users\Ann\Downloads\a.exe", r"C:\Users\Ann\Downloads\b.exe", true),
            (r"\Device\Mup\server\a.exe", r"C:\Tool\tool.exe", true),
            (r"C:\Program Files\Adobe\Acrobat\Acrobat.exe", r"C:\Users\Ann\unread.exe", true),
        ] {
            assert_eq!(strangers(a, b, r"C:\Windows", &mut facts), right, "{a} {b}");
            assert_eq!(strangers(b, a, r"C:\Windows", &mut facts), right, "{b} {a}");
        }
    }

    #[test]
    fn only_certain_answers() {
        let by_windows = [r"C:\Windows\System32\ntdll.dll", r"C:\Program Files\Common Files\microsoft shared\ink\tiptsf.dll", r"C:\Windows\System32\shell32.dll"];
        let makers = [
            ("vcruntime140.dll", "Microsoft Corporation"),
            ("mso.dll", "Microsoft Corporation"),
            ("WINWORD.EXE", "Microsoft Corporation"),
            ("FileSyncShell64.dll", "Microsoft Corporation"),
            ("Acrobat.exe", "Adobe Systems"),
            ("AdobeXMP.dll", "Adobe Systems"),
            ("7-zip.dll", "Igor Pavlov"),
            ("mscorlib.ni.dll", "Microsoft Corporation"),
        ];
        let mut facts = |f: &str| (!f.contains("unread")).then(|| Facts {
            by_windows: by_windows.contains(&f),
            company: makers.iter().find(|m| f.ends_with(&format!("\\{}", m.0))).map_or(String::new(), |m| m.1.into()),
        });
        let editor = r"D:\Tools\Editor\editor.exe";
        let explorer = r"C:\Windows\explorer.exe";
        let word = r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE";
        for (file, exe, right) in [
            (r"C:\Windows\System32\ntdll.dll", editor, Some(Windows)),
            (r"c:\windows\system32\NTDLL.DLL", r"C:\windows\system32\notepad.exe", Some(Others)), // `facts` knows it by its exact name only
            (editor, editor, Some(TheProgram)),
            (r"D:\tools\editor\plugins\x.dll", editor, Some(TheProgram)),
            // the same letters at the beginning do not make it the same folder
            (r"D:\Tools\Editor2\x.dll", editor, None),
            (r"D:\Tools\Keys\hook.dll", editor, None),
            (r"D:\hook.dll", editor, Some(Others)),
            (r"C:\Program Files\Keys\hook.dll", editor, Some(Others)),
            // somebody else's file in Windows' folder: an input method; Microsoft's: a library
            (r"C:\Windows\System32\我的输入法.ime", editor, Some(Others)),
            (r"C:\Windows\System32\vcruntime140.dll", editor, Some(Windows)),
            (r"C:\Windows\assembly\NativeImages_v4.0.30319_64\mscorlib\1\mscorlib.ni.dll", editor, Some(Windows)),
            (r"C:\Windows\assembly\NativeImages_v4.0.30319_64\Tool\1\Tool.ni.dll", editor, None),
            // graphics drivers
            (r"C:\Windows\System32\DriverStore\FileRepository\nv_dispi.inf\nvwgf2umx.dll", editor, None),
            (r"C:\Windows\SysWOW64\nvd3dum.dll", editor, None),
            (r"C:\Program Files\Common Files\microsoft shared\ink\tiptsf.dll", editor, Some(Windows)),
            // Windows' drawing: an overlay may stand in front of it
            (r"C:\Windows\System32\dxgi.dll", editor, None),
            (r"C:\Windows\System32\D3D11.dll", editor, None),
            // Explorer: only itself is the program
            (explorer, explorer, Some(TheProgram)),
            (r"C:\Windows\System32\shell32.dll", explorer, Some(Windows)),
            (r"C:\Program Files\7-Zip\7-zip.dll", explorer, Some(Others)),
            (r"C:\Users\Ann\AppData\Local\Microsoft\OneDrive\24.1\FileSyncShell64.dll", explorer, Some(Others)),
            (r"C:\Windows\System32\我的输入法.ime", explorer, Some(Others)),
            // a program with several folders, and one with a maker's common folder
            (r"C:\Program Files\Microsoft Office\root\vfs\ProgramFilesCommonX64\Microsoft Shared\Office16\mso.dll", word, None),
            (r"C:\Program Files\Common Files\Adobe\AdobeXMP.dll", r"C:\Program Files (x86)\Adobe\Acrobat\Acrobat.exe", None),
            (r"C:\Program Files\7-Zip\7-zip.dll", word, Some(Others)),
            // what programs rely on
            (r"C:\Program Files\Java\jdk-21\bin\server\jvm.dll", r"C:\Eclipse\eclipse.exe", None),
            (r"C:\Users\Ann\AppData\Local\Programs\Python\Python312\python312.dll", r"C:\work\venv\Scripts\python.exe", None),
            (r"C:\Program Files\WindowsApps\Microsoft.VCLibs.140\x.dll", r"C:\Program Files\WindowsApps\Paint_1\paint.exe", None),
            // started from a heap of all kinds of things
            (r"C:\Users\Ann\Downloads\help.dll", r"C:\Users\Ann\Downloads\tool.exe", Some(TheProgram)),
            (r"C:\Users\Ann\Downloads\other\help.dll", r"C:\Users\Ann\Downloads\tool.exe", None),
            (r"C:\Program Files\Keys\hook.dll", r"C:\tool.exe", Some(Others)),
            // nobody could look at the file, or at the program
            (r"C:\Windows\System32\unread.dll", editor, None),
            (r"C:\Program Files\Keys\unread.dll", editor, None),
            (r"C:\Program Files\7-Zip\7-zip.dll", r"D:\unread\tool.exe", None),
            (r"D:\unread\x.dll", r"D:\unread\tool.exe", Some(TheProgram)),
            // no letters
            (r"\Device\Mup\server\share\x.dll", editor, None),
            (r"C:\Program Files\Keys\hook.dll", r"\Device\Mup\server\share\tool.exe", None),
            ("", editor, None),
        ] {
            assert_eq!(whose(file, exe, r"C:\Windows", &mut facts), right, "{file} in {exe}");
        }
    }
}

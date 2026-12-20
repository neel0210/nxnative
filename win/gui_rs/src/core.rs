use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const GUI_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GAME_EXT: &[&str] = &["nsp", "xci", "nsz", "xcz"];
const COPY_CHUNK: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiSettings {
    pub files: Vec<String>,
    pub keys: String,
    pub dir: String,
    pub out: String,
    pub work_dir: String,
    pub aoc_dir: String,
    pub icon_path: String,
    pub app_name: String,
    pub bundle_id: String,
    pub package_ver: String,
    pub language: String,
    pub split: bool,
    pub iml: bool,
    pub motion: bool,
    pub show_fps: bool,
    pub repo_override: String,
    pub python_override: String,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            keys: String::new(),
            dir: String::new(),
            out: String::new(),
            work_dir: String::new(),
            aoc_dir: String::new(),
            icon_path: String::new(),
            app_name: String::new(),
            bundle_id: String::new(),
            package_ver: String::new(),
            language: String::new(),
            split: false,
            iml: true,
            motion: true,
            show_fps: true,
            repo_override: String::new(),
            python_override: String::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DoctorCheck {
    pub name: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub how: String,
    #[serde(default = "default_true")]
    pub required: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Normal,
    Dim,
    Ok,
    Error,
    Accent,
    Warn,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub text: String,
    pub kind: LogKind,
}

#[derive(Debug)]
pub enum WorkerMsg {
    DoctorDone(Vec<DoctorCheck>),
    StageProgress {
        done: u64,
        total: u64,
        name: String,
    },
    Staged {
        folder: PathBuf,
        copied: Vec<String>,
    },
    StageCancelled,
    StageError(String),
    BuildStarted {
        pid: u32,
    },
    BuildLog(LogLine),
    BuildEvent(Value),
    BuildExit(Option<i32>),
    BuildSpawnError(String),
    RepairLog(LogLine),
    RepairDone {
        ok: bool,
        summary: String,
    },
}

#[derive(Debug, Clone)]
pub enum RepairKind {
    Cmd {
        label: String,
        dedup_key: String,
        program: String,
        args: Vec<String>,
    },
    OpenUrl {
        label: String,
        url: String,
    },
}

fn pip_cmd(py: &[String], pkg: &str, label: &str) -> RepairKind {
    let mut args: Vec<String> = py[1..].to_vec();
    args.extend(
        [
            "-m",
            "pip",
            "install",
            "--disable-pip-version-check",
            "--no-input",
            pkg,
        ]
        .into_iter()
        .map(str::to_string),
    );
    RepairKind::Cmd {
        label: label.to_string(),
        dedup_key: format!("pip:{pkg}"),
        program: py[0].clone(),
        args,
    }
}

fn winget_cmd(id: &str, label: &str) -> RepairKind {
    RepairKind::Cmd {
        label: label.to_string(),
        dedup_key: format!("winget:{id}"),
        program: "winget".to_string(),
        args: [
            "install",
            "--id",
            id,
            "-e",
            "--source",
            "winget",
            "--accept-package-agreements",
            "--accept-source-agreements",
        ]
        .into_iter()
        .map(str::to_string)
        .collect(),
    }
}

pub fn repair_action_for(check: &DoctorCheck, py_cmd: Option<&[String]>) -> Option<RepairKind> {
    if check.ok {
        return None;
    }
    let name = check.name.as_str();
    if let Some(py) = py_cmd {
        let pkg = match name {
            "python module lz4.block" => Some("lz4"),
            "python module capstone" => Some("capstone>=5,<6"),
            "python module fontTools" => Some("fonttools"),
            "python module zbic" => Some("zbic"),
            "python module unicorn" => Some("unicorn"),
            "python module PIL" => Some("pillow"),
            "python zstd (compression.zstd / backports.zstd)" => Some("backports.zstd"),
            _ => None,
        };
        if let Some(p) = pkg {
            return Some(pip_cmd(py, p, "Install"));
        }
    }
    match name {
        "Python 3.12+" => Some(winget_cmd("Python.Python.3.12", "Install")),
        ".NET SDK 10" => Some(winget_cmd("Microsoft.DotNet.SDK.10", "Install")),
        "LLVM clang (20+)" | "ld64.lld (LLVM Mach-O linker)" => Some(winget_cmd("LLVM.LLVM", "Install")),
        "zstd" => Some(winget_cmd("Meta.Zstandard", "Install")),
        "spirv-cross" | "glslangValidator" => Some(winget_cmd("KhronosGroup.VulkanSDK", "Install")),
        "iPhoneOS SDK 26+" => Some(RepairKind::OpenUrl {
            label: "Download…".to_string(),
            url: "https://developer.apple.com/download/all/".to_string(),
        }),
        "Metal compiler (iphoneos)" | "Metal compiler (macosx)" => Some(RepairKind::OpenUrl {
            label: "Download…".to_string(),
            url: "https://developer.apple.com/download/all/?q=metal%20developer%20tools%20for%20windows".to_string(),
        }),
        _ => None,
    }
}

pub fn open_url(_url: &str) {
    #[cfg(windows)]
    {
        let _ = Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub fn spawn_repair(
    commands: Vec<(String, Vec<String>)>,
    cancel: Arc<AtomicBool>,
    tx: Sender<WorkerMsg>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let mut ok_all = true;
        let mut failed_count = 0usize;
        let total = commands.len();
        for (idx, (program, args)) in commands.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                    text: "Cancelled.".to_string(),
                    kind: LogKind::Error,
                }));
                let _ = tx.send(WorkerMsg::RepairDone {
                    ok: false,
                    summary: "Repair cancelled.".to_string(),
                });
                ctx.request_repaint();
                return;
            }
            let display = format!("[{}/{total}] $ {} {}", idx + 1, program, args.join(" "));
            let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                text: display,
                kind: LogKind::Accent,
            }));
            ctx.request_repaint();

            let mut cmd = Command::new(&program);
            cmd.args(&args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    ok_all = false;
                    failed_count += 1;
                    let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                        text: format!("Failed to start {program}: {e}"),
                        kind: LogKind::Error,
                    }));
                    ctx.request_repaint();
                    continue;
                }
            };

            if let Some(stderr) = child.stderr.take() {
                let tx_e = tx.clone();
                let ctx_e = ctx.clone();
                thread::spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                        if !line.trim().is_empty() {
                            let _ = tx_e.send(WorkerMsg::RepairLog(LogLine {
                                text: line,
                                kind: LogKind::Warn,
                            }));
                            ctx_e.request_repaint();
                        }
                    }
                });
            }

            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                            text: line,
                            kind: LogKind::Normal,
                        }));
                        ctx.request_repaint();
                    }
                }
            }

            let status = child.wait();
            match status {
                Ok(s) if s.success() => {
                    let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                        text: "Done.".to_string(),
                        kind: LogKind::Ok,
                    }));
                }
                Ok(s)
                    if program.eq_ignore_ascii_case("winget")
                        && s.code() == Some(WINGET_NO_APPLICABLE_UPDATE) =>
                {
                    let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                        text: "Already installed (up to date).".to_string(),
                        kind: LogKind::Ok,
                    }));
                }
                Ok(s) => {
                    ok_all = false;
                    failed_count += 1;
                    let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                        text: format!("Exited with code {:?}.", s.code()),
                        kind: LogKind::Error,
                    }));
                }
                Err(e) => {
                    ok_all = false;
                    failed_count += 1;
                    let _ = tx.send(WorkerMsg::RepairLog(LogLine {
                        text: format!("Wait error: {e}"),
                        kind: LogKind::Error,
                    }));
                }
            }
            ctx.request_repaint();
        }
        let summary = if ok_all {
            format!("Installed {total} item(s). Rechecking environment…")
        } else {
            format!("{failed_count} of {total} install step(s) failed. See log below.")
        };
        let _ = tx.send(WorkerMsg::RepairDone {
            ok: ok_all,
            summary,
        });
        ctx.request_repaint();
    });
}

pub fn is_repo(p: &Path) -> bool {
    p.join("win").join("build_ipa_windows.py").is_file()
        && p.join("scripts").join("build_ipa_from_nsp.py").is_file()
}

pub fn find_repo(override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(ov) = override_path {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if is_repo(&p) {
                return Some(fs::canonicalize(&p).unwrap_or(p));
            }
        }
    }
    if let Ok(env_repo) = env::var("NXW_REPO") {
        let p = PathBuf::from(env_repo);
        if is_repo(&p) {
            return Some(fs::canonicalize(&p).unwrap_or(p));
        }
    }
    let mut starts = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            starts.push(dir.to_path_buf());
        }
    }
    if let Ok(cwd) = env::current_dir() {
        starts.push(cwd);
    }
    for s in starts {
        let mut cur = Some(s.as_path());
        for _ in 0..7 {
            if let Some(d) = cur {
                if is_repo(d) {
                    return Some(fs::canonicalize(d).unwrap_or_else(|_| d.to_path_buf()));
                }
                cur = d.parent();
            } else {
                break;
            }
        }
    }
    None
}

pub fn settings_path(repo: Option<&Path>) -> PathBuf {
    if let Some(r) = repo {
        r.join("win").join("gui_settings.json")
    } else if let Ok(exe) = env::current_exe() {
        exe.parent()
            .unwrap_or_else(|| Path::new("."))
            .join("gui_settings.json")
    } else {
        PathBuf::from("gui_settings.json")
    }
}

pub fn load_settings(path: &Path) -> GuiSettings {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(path: &Path, s: &GuiSettings) {
    if let Ok(txt) = serde_json::to_string_pretty(s) {
        let _ = fs::write(path, txt);
    }
}

pub fn which_cmd(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string())
            .split(';')
            .map(|s| s.trim().to_string())
            .collect()
    } else {
        vec![String::new()]
    };
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        for ext in &exts {
            if !ext.is_empty() {
                let c = dir.join(format!("{name}{ext}"));
                if c.is_file() {
                    return Some(c);
                }
            }
        }
    }
    None
}

fn probe_python_version(cmd: &[String]) -> Option<(u32, u32)> {
    let mut c = Command::new(&cmd[0]);
    for a in &cmd[1..] {
        c.arg(a);
    }
    c.arg("-c")
        .arg("import sys; print(f'{sys.version_info[0]}.{sys.version_info[1]}')")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let out = c.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().last()?.trim();
    let mut it = line.split('.');
    let maj = it.next()?.parse::<u32>().ok()?;
    let min = it.next()?.parse::<u32>().ok()?;
    Some((maj, min))
}

// Probing Python spawns up to six interpreter processes (py launcher versions +
// python3/python). That must never run on the UI thread per frame: frame-path
// callers use find_python_cached(), explicit actions (Recheck, Install All
// finishing, Build) clear or refresh the cache.
fn python_cache() -> &'static Mutex<Option<(String, Option<Vec<String>>)>> {
    static CACHE: OnceLock<Mutex<Option<(String, Option<Vec<String>>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn clear_python_cache() {
    if let Ok(mut g) = python_cache().lock() {
        *g = None;
    }
}

/// Cached probe result; probes (spawning processes) only on first call after a
/// clear. Safe to call every frame.
pub fn find_python_cached(override_path: Option<&str>) -> Option<Vec<String>> {
    let key = override_path.unwrap_or_default().trim().to_string();
    if let Ok(g) = python_cache().lock() {
        if let Some((k, v)) = &*g {
            if *k == key {
                return v.clone();
            }
        }
    }
    find_python(override_path)
}

pub fn find_python(override_path: Option<&str>) -> Option<Vec<String>> {
    let found = find_python_uncached(override_path);
    if let Ok(mut g) = python_cache().lock() {
        *g = Some((
            override_path.unwrap_or_default().trim().to_string(),
            found.clone(),
        ));
    }
    found
}

fn find_python_uncached(override_path: Option<&str>) -> Option<Vec<String>> {
    if let Some(ov) = override_path {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            return Some(vec![trimmed.to_string()]);
        }
    }
    if let Ok(env_py) = env::var("NXW_PYTHON") {
        if !env_py.trim().is_empty() {
            return Some(vec![env_py]);
        }
    }
    let mut candidates: Vec<Vec<String>> = Vec::new();
    if let Some(py) = which_cmd("py") {
        let p = py.to_string_lossy().to_string();
        for ver in ["-3.14", "-3.13", "-3.12", "-3"] {
            candidates.push(vec![p.clone(), ver.to_string()]);
        }
    }
    for name in ["python3", "python"] {
        if let Some(p) = which_cmd(name) {
            let low = p.to_string_lossy().to_lowercase();
            if !low.contains("windowsapps") {
                candidates.push(vec![p.to_string_lossy().to_string()]);
            }
        }
    }
    let mut best_any: Option<((u32, u32), Vec<String>)> = None;
    for cand in candidates {
        if let Some(ver) = probe_python_version(&cand) {
            if ver >= (3, 12) {
                return Some(cand);
            }
            if best_any.as_ref().map(|(v, _)| ver > *v).unwrap_or(true) {
                best_any = Some((ver, cand));
            }
        }
    }
    best_any.map(|(_, c)| c)
}

pub fn is_game_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| GAME_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn title_id_from_name(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i + 18 <= bytes.len() {
        if bytes[i] == b'[' && bytes[i + 17] == b']' {
            let slice = &bytes[i + 1..i + 17];
            if slice.iter().all(|b| b.is_ascii_hexdigit()) {
                return Some(String::from_utf8_lossy(slice).to_ascii_uppercase());
            }
        }
        i += 1;
    }
    None
}

pub fn title_id(files: &[String]) -> Option<String> {
    files.iter().find_map(|f| {
        Path::new(f)
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(title_id_from_name)
    })
}

pub fn file_kind_badge(path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if let Some(tid) = title_id_from_name(name) {
        if tid.ends_with("000") {
            "BASE".to_string()
        } else if tid.ends_with("800") {
            "UPD".to_string()
        } else {
            "DLC".to_string()
        }
    } else {
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("FILE")
            .to_ascii_uppercase()
    }
}

pub fn human_bytes(n: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if n as f64 >= GIB {
        format!("{:.2} GB", n as f64 / GIB)
    } else {
        format!("{:.0} MB", n as f64 / MIB)
    }
}

pub fn format_seconds(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    }
}

pub fn stage_folder(
    files: &[String],
    cancel: &Arc<AtomicBool>,
    tx: &Sender<WorkerMsg>,
) -> Result<(PathBuf, Vec<String>), Option<String>> {
    if files.is_empty() {
        return Err(Some("No game files selected.".to_string()));
    }
    let resolved: Vec<PathBuf> = files
        .iter()
        .map(|f| fs::canonicalize(f).unwrap_or_else(|_| PathBuf::from(f)))
        .collect();

    let mut seen = HashSet::new();
    for f in &resolved {
        let low = f
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !seen.insert(low.clone()) {
            return Err(Some(format!(
                "Two picked files have the same name ({low}). Remove one of them."
            )));
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(None);
    }

    let mut sizes = Vec::with_capacity(resolved.len());
    let mut total = 0u64;
    for f in &resolved {
        let sz = fs::metadata(f)
            .map_err(|e| Some(format!("Cannot read {}: {e}", f.display())))?
            .len();
        sizes.push(sz);
        total += sz;
    }

    let parent = resolved[0]
        .parent()
        .ok_or_else(|| Some("Invalid game file path.".to_string()))?;

    let all_same_parent = resolved.iter().all(|f| f.parent() == Some(parent));
    if all_same_parent {
        if let Ok(entries) = fs::read_dir(parent) {
            let folder_games: HashSet<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| is_game_file(p))
                .map(|p| fs::canonicalize(&p).unwrap_or(p))
                .collect();
            let picked_set: HashSet<PathBuf> = resolved.iter().cloned().collect();
            if folder_games == picked_set {
                let _ = tx.send(WorkerMsg::StageProgress {
                    done: total,
                    total,
                    name: String::new(),
                });
                return Ok((parent.to_path_buf(), Vec::new()));
            }
        }
    }

    let tid = title_id(files);
    let stem = resolved[0]
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("game");
    let tag: String = tid.as_deref().unwrap_or(stem).chars().take(40).collect();
    let dst = parent.join(format!("{tag}_nxw"));
    fs::create_dir_all(&dst).map_err(|e| Some(format!("Cannot create {}: {e}", dst.display())))?;

    let wanted_names: HashSet<String> = resolved
        .iter()
        .filter_map(|f| {
            f.file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
        })
        .collect();

    if let Ok(entries) = fs::read_dir(&dst) {
        for e in entries.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.ends_with(".partial") {
                let _ = fs::remove_file(&p);
            } else if is_game_file(&p) && !wanted_names.contains(name) {
                let _ = fs::remove_file(&p);
            }
        }
    }

    let mut copied = Vec::new();
    let mut done = 0u64;
    let mut last_report = Instant::now();

    for (f, size) in resolved.iter().zip(sizes.iter().copied()) {
        if cancel.load(Ordering::Relaxed) {
            return Err(None);
        }
        let fname = f
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Some("Invalid filename.".to_string()))?;
        let target = dst.join(fname);
        if target.is_dir() {
            return Err(Some(format!(
                "{} is a folder; remove it and build again.",
                target.display()
            )));
        }
        if target.exists() && same_file_identity(f, &target) {
            done += size;
            let _ = tx.send(WorkerMsg::StageProgress {
                done,
                total,
                name: fname.to_string(),
            });
            continue;
        }
        let partial = dst.join(format!("{fname}.partial"));
        if fs::hard_link(f, &partial).is_err() {
            let copy_res = (|| -> Result<(), Option<String>> {
                let mut src =
                    File::open(f).map_err(|e| Some(format!("Open {}: {e}", f.display())))?;
                let mut out = File::create(&partial)
                    .map_err(|e| Some(format!("Create {}: {e}", partial.display())))?;
                let mut buf = vec![0u8; COPY_CHUNK];
                let mut written = 0u64;
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(None);
                    }
                    let n = src
                        .read(&mut buf)
                        .map_err(|e| Some(format!("Read {}: {e}", f.display())))?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])
                        .map_err(|e| Some(format!("Write {}: {e}", partial.display())))?;
                    written += n as u64;
                    if last_report.elapsed().as_millis() >= 60 {
                        last_report = Instant::now();
                        let _ = tx.send(WorkerMsg::StageProgress {
                            done: done + written,
                            total,
                            name: fname.to_string(),
                        });
                    }
                }
                Ok(())
            })();
            if let Err(err) = copy_res {
                let _ = fs::remove_file(&partial);
                return Err(err);
            }
            copied.push(fname.to_string());
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&partial);
            return Err(None);
        }
        if let Err(e) = fs::rename(&partial, &target) {
            let _ = fs::remove_file(&partial);
            return Err(Some(format!("Rename {}: {e}", target.display())));
        }
        done += size;
        let _ = tx.send(WorkerMsg::StageProgress {
            done,
            total,
            name: fname.to_string(),
        });
    }

    Ok((dst, copied))
}

fn same_file_identity(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    match (ma.modified(), mb.modified()) {
        (Ok(ta), Ok(tb)) => ta == tb,
        _ => false,
    }
}

const WINGET_NO_APPLICABLE_UPDATE: i32 = -1978335189; // 0x8A15002B: already installed, up to date

fn enhanced_path() -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut push_unique = |p: String| {
        if !p.is_empty() && !parts.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            parts.push(p);
        }
    };
    if let Ok(cur) = env::var("PATH") {
        for s in cur.split(';') {
            push_unique(s.to_string());
        }
    }
    #[cfg(windows)]
    {
        for key in [
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            r"HKCU\Environment",
        ] {
            if let Ok(out) = Command::new("reg")
                .args(["query", key, "/v", "Path"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            {
                let txt = String::from_utf8_lossy(&out.stdout);
                for line in txt.lines() {
                    if let Some(idx) = line.find("REG_EXPAND_SZ").or_else(|| line.find("REG_SZ")) {
                        let rest = line[idx..]
                            .splitn(3, char::is_whitespace)
                            .nth(2)
                            .unwrap_or("")
                            .trim();
                        for s in rest.split(';') {
                            let expanded = expand_env_vars(s);
                            push_unique(expanded);
                        }
                    }
                }
            }
        }
        if let Ok(pf) = env::var("ProgramFiles") {
            let llvm = PathBuf::from(&pf).join("LLVM").join("bin");
            if llvm.is_dir() {
                push_unique(llvm.to_string_lossy().to_string());
            }
            let dn = PathBuf::from(&pf).join("dotnet");
            if dn.is_dir() {
                push_unique(dn.to_string_lossy().to_string());
            }
        }
        if let Ok(la) = env::var("LOCALAPPDATA") {
            let links = PathBuf::from(&la)
                .join("Microsoft")
                .join("WinGet")
                .join("Links");
            if links.is_dir() {
                push_unique(links.to_string_lossy().to_string());
            }
        }
    }
    parts.join(";")
}

#[cfg(windows)]
fn expand_env_vars(s: &str) -> String {
    let mut out = s.to_string();
    for var in [
        "SystemRoot",
        "WINDIR",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        let token = format!("%{var}%");
        if out
            .to_ascii_lowercase()
            .contains(&token.to_ascii_lowercase())
        {
            if let Ok(val) = env::var(var) {
                let low_out = out.to_ascii_lowercase();
                let low_tok = token.to_ascii_lowercase();
                if let Some(pos) = low_out.find(&low_tok) {
                    out.replace_range(pos..pos + token.len(), &val);
                }
            }
        }
    }
    out
}

pub fn spawn_doctor(
    repo: Option<PathBuf>,
    py_cmd: Option<Vec<String>>,
    tx: Sender<WorkerMsg>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let res = (|| -> Result<Vec<DoctorCheck>, String> {
            let r = repo
                .ok_or_else(|| "repository not found beside the exe (set NXW_REPO)".to_string())?;
            let py = py_cmd
                .ok_or_else(|| "no Python 3.12+ found on PATH (set NXW_PYTHON)".to_string())?;
            let mut cmd = Command::new(&py[0]);
            for a in &py[1..] {
                cmd.arg(a);
            }
            cmd.arg(r.join("win").join("doctor.py")).arg("--json");
            cmd.env("PATH", enhanced_path());
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let out = cmd.output().map_err(|e| format!("doctor.py: {e}"))?;
            let checks: Vec<DoctorCheck> = serde_json::from_slice(&out.stdout)
                .map_err(|e| format!("doctor.py JSON parse failed: {e}"))?;
            Ok(checks)
        })();
        let checks = match res {
            Ok(c) => c,
            Err(msg) => vec![DoctorCheck {
                name: msg,
                ok: false,
                detail: String::new(),
                how: String::new(),
                required: true,
            }],
        };
        let _ = tx.send(WorkerMsg::DoctorDone(checks));
        ctx.request_repaint();
    });
}

pub fn spawn_build(
    repo: PathBuf,
    py_cmd: Vec<String>,
    folder: PathBuf,
    settings: GuiSettings,
    tx: Sender<WorkerMsg>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let mut cmd = Command::new(&py_cmd[0]);
        for a in &py_cmd[1..] {
            cmd.arg(a);
        }
        cmd.arg("-u")
            .arg(repo.join("win").join("build_ipa_windows.py"))
            .arg(&folder)
            .arg("-k")
            .arg(&settings.keys)
            .arg("--progress")
            .arg("json");

        if !settings.out.trim().is_empty() {
            cmd.arg("-o").arg(settings.out.trim());
        }
        if !settings.work_dir.trim().is_empty() {
            cmd.arg("--work-dir").arg(settings.work_dir.trim());
        }
        if !settings.aoc_dir.trim().is_empty() {
            cmd.arg("--aoc-dir").arg(settings.aoc_dir.trim());
        }
        if !settings.icon_path.trim().is_empty() {
            cmd.arg("--icon").arg(settings.icon_path.trim());
        }
        if !settings.app_name.trim().is_empty() {
            cmd.arg("--app-name").arg(settings.app_name.trim());
        }
        if !settings.bundle_id.trim().is_empty() {
            cmd.arg("--bundle-id").arg(settings.bundle_id.trim());
        }
        if !settings.package_ver.trim().is_empty() {
            cmd.arg("-p").arg(settings.package_ver.trim());
        }
        if !settings.language.trim().is_empty() {
            cmd.arg("-l").arg(settings.language.trim());
        }
        if settings.split {
            cmd.arg("--split-data");
        }
        cmd.arg(if settings.iml {
            "--entitlements"
        } else {
            "--no-entitlements"
        });
        if !settings.motion {
            cmd.arg("--no-motion");
        }
        if !settings.show_fps {
            cmd.arg("--no-show-fps");
        }

        cmd.current_dir(&repo)
            .env("PATH", enhanced_path())
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mods_candidates = [
            Some(folder.join("mods")),
            settings
                .files
                .first()
                .and_then(|f| Path::new(f).parent().map(|p| p.join("mods"))),
        ];
        if let Some(mods) = mods_candidates.into_iter().flatten().find(|d| d.is_dir()) {
            cmd.env("NXW_MODS_DIR", &mods);
            let _ = tx.send(WorkerMsg::BuildLog(LogLine {
                text: format!("Mods  {}", mods.display()),
                kind: LogKind::Dim,
            }));
        }

        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child: Child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(WorkerMsg::BuildSpawnError(e.to_string()));
                ctx.request_repaint();
                return;
            }
        };

        let _ = tx.send(WorkerMsg::BuildStarted { pid: child.id() });
        ctx.request_repaint();

        if let Some(stderr) = child.stderr.take() {
            let tx_err = tx.clone();
            let ctx_err = ctx.clone();
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        let kind = if line.contains("[RED]")
                            || line.contains("Traceback")
                            || line.contains("Error")
                        {
                            LogKind::Error
                        } else {
                            LogKind::Warn
                        };
                        let _ = tx_err.send(WorkerMsg::BuildLog(LogLine { text: line, kind }));
                        ctx_err.request_repaint();
                    }
                }
            });
        }

        if let Some(stdout) = child.stdout.take() {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.starts_with('{') {
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        if v.is_object() {
                            let _ = tx.send(WorkerMsg::BuildEvent(v));
                            ctx.request_repaint();
                            continue;
                        }
                    }
                }
                if !line.trim().is_empty() {
                    let kind = if line.contains("[RED]")
                        || line.contains("Traceback")
                        || line.contains("Error")
                    {
                        LogKind::Error
                    } else {
                        LogKind::Normal
                    };
                    let _ = tx.send(WorkerMsg::BuildLog(LogLine { text: line, kind }));
                    ctx.request_repaint();
                }
            }
        }

        let code = child.wait().ok().and_then(|s| s.code());
        let _ = tx.send(WorkerMsg::BuildExit(code));
        ctx.request_repaint();
    });
}

pub fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .spawn();
    }
}

pub fn reveal_in_explorer(_path: &Path) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
}

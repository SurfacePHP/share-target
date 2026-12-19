mod abi;

use serde_json::{json, Value};
use std::{
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Mutex,
    },
    time::Instant,
};
type Reply = Result<Value, String>;
struct Job {
    id: String,
    start: Instant,
    rx: Receiver<Reply>,
}
static JOB: Mutex<Option<Job>> = Mutex::new(None);
fn dispatch(op: &str, p: &Value) -> Reply {
    let mut slot = JOB.lock().map_err(|_| "worker unavailable")?;
    if op == "poll" {
        let job = slot
            .as_ref()
            .filter(|j| p["request"] == j.id)
            .ok_or("unknown request")?;
        let result = match job.rx.try_recv() {
            Ok(v) => v.map(|v| json!({"done":true,"value":v})),
            Err(TryRecvError::Empty) if job.start.elapsed().as_secs() < 600 => {
                return Ok(json!({"done":false}))
            }
            _ => Err("worker interrupted or timed out".into()),
        };
        *slot = None;
        return result;
    }
    if slot
        .as_ref()
        .is_some_and(|j| j.start.elapsed().as_secs() < 600)
    {
        return Err("busy".into());
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .to_string();
    let (tx, rx) = mpsc::channel();
    let op = op.to_owned();
    let p = p.clone();
    std::thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(perform(&op, &p).map_err(|e| e.to_string()));
        })
        .map_err(|_| "cannot spawn worker")?;
    *slot = Some(Job {
        id: id.clone(),
        rx,
        start: Instant::now(),
    });
    Ok(json!({"request":id}))
}
type Outcome<T = Value> = Result<T, Box<dyn std::error::Error>>;
use std::path::PathBuf;
fn root() -> Outcome<PathBuf> {
    if let Some(dir) = std::env::var_os("SURFACE_DATA_DIR") {
        return Ok(dir.into());
    }
    let id = std::env::var("SURFACE_APP_ID")?;
    if id.is_empty()
        || id.starts_with('.')
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
    {
        return Err("invalid app ID".into());
    }
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var("HOME")?).join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or(PathBuf::from(std::env::var("HOME")?).join(".local/share"))
    };
    Ok(base.join(id))
}

fn directory() -> Outcome<PathBuf> {
    let path = root()?.join(env!("CARGO_PKG_NAME"));
    if !path.is_absolute() {
        return Err("absolute app data directory required".into());
    }
    std::fs::create_dir_all(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(path)
}

use std::{
    fs,
    io::{Read, Write},
};
fn valid(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn import(dir: &std::path::Path) -> Outcome<()> {
    let args: Vec<_> = std::env::args_os()
        .skip(if cfg!(windows) { 1 } else { 2 })
        .collect();
    if args.first().is_none_or(|v| v != "--surface-share") {
        return Ok(());
    }
    if !(2..=9).contains(&args.len()) {
        return Err("select one to eight files".into());
    }
    let mut prompt = String::from("Import these files into the application?");
    for arg in &args[1..] {
        let path = arg.to_str().ok_or("invalid file name")?;
        if !std::path::Path::new(path).is_absolute()
            || path.chars().any(char::is_control)
            || path.len() > 1024
        {
            return Err("invalid file name".into());
        }
        #[cfg(windows)]
        if !path.as_bytes()[0].is_ascii_alphabetic()
            || path.as_bytes().get(1) != Some(&b':')
            || path[2..].contains(':')
        {
            return Err("local drive required".into());
        }
        prompt.push('\n');
        prompt.push_str(path);
    }
    #[cfg(target_os = "linux")]
    let consent = std::process::Command::new("zenity")
        .args(["--question", "--no-markup", "--text", &prompt])
        .status()?;
    #[cfg(windows)]
    let consent=std::process::Command::new("powershell.exe")
        .env("SURFACE_SHARE_PROMPT",prompt)
        .args(["-STA","-NoProfile","-Command","$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Windows.Forms; if ([Windows.Forms.MessageBox]::Show($env:SURFACE_SHARE_PROMPT, 'Share', 'YesNo') -ne 'Yes') {exit 1}"]).status()?;
    if !consent.success() {
        return Ok(());
    }
    if fs::read_dir(dir)?
        .flatten()
        .filter(|e| valid(&e.file_name().to_string_lossy()))
        .count()
        >= 8
    {
        return Err("inbox full".into());
    }
    let temp = tempfile::tempdir_in(dir)?;
    let mut left = 32 * 1024 * 1024u64;
    for (index, arg) in args[1..].iter().enumerate() {
        let path = PathBuf::from(arg);
        if !path.is_absolute() || !path.symlink_metadata()?.is_file() {
            return Err("expected local regular file".into());
        }
        let mut input = fs::File::open(path)?.take(left + 1);
        let mut out = fs::File::create_new(temp.path().join(format!("{index}.bin")))?;
        let n = std::io::copy(&mut input, &mut out)?;
        out.flush()?;
        left = left.checked_sub(n).ok_or("32 MiB maximum")?;
    }
    fs::rename(
        temp.path(),
        dir.join(uuid::Uuid::new_v4().simple().to_string()),
    )?;
    Ok(())
}
fn perform(op: &str, p: &Value) -> Outcome {
    let dir = directory()?;
    if op == "remove" {
        let id = p["id"].as_str().filter(|s| valid(s)).ok_or("invalid id")?;
        fs::remove_dir_all(dir.join(id))?;
        return Ok(json!(true));
    }
    if op != "peek" {
        return Err("unknown operation".into());
    }
    static IMPORTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !IMPORTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        import(&dir)?;
    }
    let mut items = Vec::new();
    for item in fs::read_dir(&dir)? {
        let item = item?;
        let id = item.file_name().to_string_lossy().into_owned();
        if valid(&id) && item.file_type()?.is_dir() {
            items.push((item.metadata()?.modified()?, id))
        }
    }
    let Some((_, id)) = items.into_iter().min() else {
        return Ok(Value::Null);
    };
    let mut files = vec![];
    for i in 0..8 {
        let path = dir.join(&id).join(format!("{i}.bin"));
        if !path.is_file() {
            break;
        }
        files.push(json!({"path":path,"bytes":path.metadata()?.len(),"mime":null}));
    }
    Ok(json!({"id":id,"files":files,"text":null}))
}
#[test]
fn ids() {
    assert!(!valid("../"));
    assert!(valid(&"b".repeat(32)));
}

mod abi;

use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
type Reply = Result<Value, String>;
struct Job {
    id: String,
    start: Instant,
    rx: Receiver<Reply>,
    cancel: Arc<AtomicBool>,
    worker: std::thread::JoinHandle<()>,
}
static JOB: Mutex<Option<Job>> = Mutex::new(None);

#[no_mangle]
pub extern "C" fn surface_plugin_shutdown() {
    if let Some(job) = JOB.lock().unwrap_or_else(|e| e.into_inner()).take() {
        job.cancel.store(true, Ordering::Release);
        let start = Instant::now();
        while !job.worker.is_finished() && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        if job.worker.is_finished() {
            let _ = job.worker.join();
        }
    }
}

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
            _ => {
                job.cancel.store(true, Ordering::Release);
                Err("worker interrupted or timed out".into())
            }
        };
        *slot = None;
        return result;
    }
    if slot
        .as_ref()
        .is_some_and(|j| !j.worker.is_finished() || j.start.elapsed().as_secs() < 600)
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
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let worker = std::thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(perform(&op, &p, &stop).map_err(|e| e.to_string()));
        })
        .map_err(|_| "cannot spawn worker")?;
    *slot = Some(Job {
        id: id.clone(),
        rx,
        start: Instant::now(),
        cancel,
        worker,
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
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&path)?;
    if !path.symlink_metadata()?.is_dir() {
        return Err("invalid inbox directory".into());
    }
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
fn confirm(prompt: &str, stop: &AtomicBool) -> Outcome<bool> {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "linux")]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new("zenity");
        command
            .args([
                "--question",
                "--no-markup",
                "--text",
                prompt,
                "--timeout=300",
            ])
            .env("ZENITY_OK", "0")
            .env("ZENITY_CANCEL", "42")
            .env("ZENITY_ESC", "42")
            .env("ZENITY_ERROR", "43")
            .env("ZENITY_TIMEOUT", "44");
        let parent = std::process::id();
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::EINTR));
                }
                Ok(())
            });
        }
        command
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut command = Command::new("powershell.exe");
        command.env("SURFACE_SHARE_PROMPT", prompt)
            .args(["-STA", "-NoProfile", "-NonInteractive", "-Command",
                "$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Windows.Forms; if ([Windows.Forms.MessageBox]::Show($env:SURFACE_SHARE_PROMPT, 'Share', 'YesNo') -ne 'Yes') {exit 42}"]);
        command
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "confirmation unavailable")?;
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) || start.elapsed().as_secs() >= 300 {
            let _ = child.kill();
            let _ = child.wait();
            return Err("confirmation timed out or interrupted".into());
        }
        if let Some(status) = child.try_wait()? {
            return match status.code() {
                Some(0) => Ok(true),
                Some(42) => Ok(false),
                Some(44) => Err("confirmation timed out".into()),
                _ => Err("confirmation failed".into()),
            };
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

// Serialize the capacity check and publication across independent launches.
// Keep the lock out of the user interaction and release it on process exit.
fn lock(dir: &std::path::Path, stop: &AtomicBool) -> Outcome<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let guard = options.open(dir.join(".inbox.lock"))?;
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) || start.elapsed().as_secs() >= 10 {
            return Err("inbox busy".into());
        }
        match guard.try_lock() {
            Ok(()) => return Ok(guard),
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            Err(fs::TryLockError::Error(err)) => return Err(err.into()),
        }
    }
}

fn import(dir: &std::path::Path, stop: &AtomicBool) -> Outcome<()> {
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
    if !confirm(&prompt, stop)? {
        return Ok(());
    }
    let _guard = lock(dir, stop)?;
    let mut count = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if valid(&name) {
            count += 1;
        } else if name.strip_prefix(".import-").is_some_and(valid) && entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        }
    }
    if count >= 8 {
        return Err("inbox full".into());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let temp = tempfile::Builder::new()
        .prefix(&format!(".import-{id}"))
        .rand_bytes(0)
        .tempdir_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700))?;
    }
    let mut left = 32 * 1024 * 1024u64;
    for (index, arg) in args[1..].iter().enumerate() {
        let path = PathBuf::from(arg);
        if !path.is_absolute() || !path.symlink_metadata()?.is_file() {
            return Err("expected local regular file".into());
        }
        let mut source = fs::OpenOptions::new();
        let mut destination = fs::OpenOptions::new();
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            source.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            destination.mode(0o600);
        }
        let mut input = source.read(true).open(path)?;
        if !input.metadata()?.is_file() {
            return Err("expected local regular file".into());
        }
        let mut out = destination
            .write(true)
            .create_new(true)
            .open(temp.path().join(format!("{index}.bin")))?;
        let mut buffer = [0; 65536];
        loop {
            if stop.load(Ordering::Acquire) {
                return Err("import interrupted".into());
            }
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            left = left.checked_sub(n as u64).ok_or("32 MiB maximum")?;
            out.write_all(&buffer[..n])?;
        }
        out.sync_all()?;
    }
    if stop.load(Ordering::Acquire) {
        return Err("import interrupted".into());
    }
    fs::rename(temp.path(), dir.join(id))?;
    Ok(())
}
fn perform(op: &str, p: &Value, stop: &AtomicBool) -> Outcome {
    if !matches!(op, "peek" | "remove") {
        return Err("unknown operation".into());
    }
    let dir = directory()?;
    if op == "remove" {
        let id = p["id"].as_str().filter(|s| valid(s)).ok_or("invalid id")?;
        let _guard = lock(&dir, stop)?;
        match fs::remove_dir_all(dir.join(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        return Ok(json!(true));
    }
    static IMPORTED: AtomicBool = AtomicBool::new(false);
    if !IMPORTED.swap(true, Ordering::SeqCst) {
        import(&dir, stop)?;
    }
    let _guard = lock(&dir, stop)?;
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
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {
                files.push(json!({"path":path,"bytes":meta.len(),"mime":null}))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !files.is_empty() => break,
            _ => return Err("invalid inbox file".into()),
        };
    }
    Ok(json!({"id":id,"files":files,"text":null}))
}
#[test]
fn ids() {
    assert!(!valid("../"));
    assert!(valid(&"b".repeat(32)));
}

#[test]
fn stop_interrupts_waiting_for_another_import() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let guard = lock(dir.path(), &stop).unwrap();
    stop.store(true, Ordering::Release);
    assert!(lock(dir.path(), &stop).is_err());
    drop(guard);
    stop.store(false, Ordering::Release);
    assert!(lock(dir.path(), &stop).is_ok());
}

//! Integration tests for `install.sh` (syntax, checksum verification, atomic install,
//! `--service`, `--uninstall`, `--purge`, and `--version latest`).

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

type TestResult = Result<(), Box<dyn Error>>;
static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Result<Self, Box<dyn Error>> {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tether-install-{prefix}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct MockReleaseServer {
    base_url: String,
    addr: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockReleaseServer {
    fn start(routes: HashMap<String, Vec<u8>>) -> Result<Self, Box<dyn Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?.to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = incoming else {
                    break;
                };
                serve_connection(stream, &routes);
            }
        });
        Ok(Self {
            base_url: format!("http://{addr}"),
            addr,
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for MockReleaseServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(&self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve_connection(mut stream: TcpStream, routes: &HashMap<String, Vec<u8>>) {
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut header = String::new();
    while reader.read_line(&mut header).is_ok() {
        if header.trim().is_empty() {
            break;
        }
        header.clear();
    }
    let path = request_line.split_whitespace().nth(1).unwrap_or("");
    if let Some(body) = routes.get(path) {
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.write_all(body);
    } else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let _ = stream.flush();
}

const ASSET: &str = "tether_linux_amd64.tar.gz";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build_tarball(dir: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let stage = dir.join("stage");
    fs::create_dir_all(&stage)?;
    for (name, body) in [
        ("tether", "#!/bin/sh\necho tether-stub\n"),
        ("tetherd", "#!/bin/sh\necho tetherd-stub\n"),
    ] {
        let p = stage.join(name);
        fs::write(&p, body)?;
        #[cfg(unix)]
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755))?;
    }
    let archive = dir.join("bundle.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&stage)
        .args(["tether", "tetherd"])
        .status()?;
    assert!(status.success(), "tar failed to package stub binaries");
    Ok(fs::read(&archive)?)
}

fn sha256_hex(dir: &Path, name: &str, bytes: &[u8]) -> Result<String, Box<dyn Error>> {
    let path = dir.join(name);
    fs::write(&path, bytes)?;
    let out = match Command::new("sha256sum").arg(&path).output() {
        Ok(o) => o,
        Err(_) => Command::new("shasum")
            .args(["-a", "256"])
            .arg(&path)
            .output()?,
    };
    assert!(out.status.success(), "sha256 tool failed");
    Ok(String::from_utf8(out.stdout)?
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string())
}

fn make_routes(
    dir: &Path,
    prefix: &str,
    corrupt: bool,
    unit: Option<&[u8]>,
) -> Result<HashMap<String, Vec<u8>>, Box<dyn Error>> {
    let tarball = build_tarball(dir)?;
    let digest = if corrupt {
        "0".repeat(64)
    } else {
        sha256_hex(dir, "bundle.sha", &tarball)?
    };
    let mut checksums = format!("{digest}  {ASSET}\n");
    let mut routes = HashMap::new();
    routes.insert(format!("{prefix}/{ASSET}"), tarball);
    if let Some(unit_bytes) = unit {
        let unit_digest = sha256_hex(dir, "unit.sha", unit_bytes)?;
        checksums.push_str(&format!("{unit_digest}  tetherd.service\n"));
        routes.insert(format!("{prefix}/tetherd.service"), unit_bytes.to_vec());
    }
    routes.insert(format!("{prefix}/checksums.txt"), checksums.into_bytes());
    Ok(routes)
}

fn run_installer(
    shell: &str,
    env: &[(&str, String)],
    args: &[&str],
) -> Result<(String, i32), Box<dyn Error>> {
    let mut cmd = Command::new(shell);
    cmd.arg(repo_root().join("install.sh"))
        .args(args)
        .env_clear();
    if let Ok(path) = std::env::var("PATH") {
        cmd.env("PATH", path);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let output = cmd.output()?;
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok((combined, output.status.code().unwrap_or(-1)))
}

fn base_env(home: &Path, bindir: &Path, url: &str) -> Vec<(&'static str, String)> {
    vec![
        ("HOME", home.to_string_lossy().into_owned()),
        ("TETHER_OS", "linux".to_string()),
        ("TETHER_ARCH", "amd64".to_string()),
        ("TETHER_INSTALL_DIR", bindir.to_string_lossy().into_owned()),
        ("TETHER_RELEASE_BASE_URL", url.to_string()),
    ]
}

#[test]
fn installer_is_valid_bash_and_posix_sh() -> TestResult {
    for shell in ["bash", "sh"] {
        let out = Command::new(shell)
            .arg("-n")
            .arg(repo_root().join("install.sh"))
            .output()?;
        assert!(
            out.status.success(),
            "{shell} -n failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

#[test]
fn install_happy_path_default_v0_1_0_beta() -> TestResult {
    let dir = TempDir::new("happy")?;
    let home = dir.path().join("home");
    let bindir = dir.path().join("bin");
    fs::create_dir_all(&home)?;
    let routes = make_routes(dir.path(), "/download/v0.1.0", false, None)?;
    let srv = MockReleaseServer::start(routes)?;

    let (out, code) = run_installer("bash", &base_env(&home, &bindir, &srv.base_url), &[])?;
    assert_eq!(code, 0, "installer failed:\n{out}");
    assert!(out.contains("v0.1.0 (beta)"), "missing beta notice:\n{out}");

    for (bin_name, expected) in [("tether", "tether-stub"), ("tetherd", "tetherd-stub")] {
        let bin = bindir.join(bin_name);
        #[cfg(unix)]
        assert_ne!(fs::metadata(&bin)?.permissions().mode() & 0o111, 0);
        let run = Command::new(&bin).output()?;
        assert!(run.status.success());
        assert!(String::from_utf8_lossy(&run.stdout).contains(expected));
    }
    let profile = fs::read_to_string(home.join(".profile"))?;
    assert!(profile.contains("tether installer") && profile.contains(&*bindir.to_string_lossy()));
    Ok(())
}

#[test]
fn install_checksum_mismatch_aborts_cleanly() -> TestResult {
    let dir = TempDir::new("corrupt")?;
    let home = dir.path().join("home");
    let bindir = dir.path().join("bin");
    fs::create_dir_all(&home)?;
    let routes = make_routes(dir.path(), "/download/v0.1.0", true, None)?;
    let srv = MockReleaseServer::start(routes)?;

    let (out, code) = run_installer("sh", &base_env(&home, &bindir, &srv.base_url), &[])?;
    assert_ne!(code, 0, "expected failure:\n{out}");
    assert!(out.contains("checksum mismatch"), "{out}");
    assert!(!bindir.join("tether").exists() && !bindir.join("tetherd").exists());
    Ok(())
}

#[test]
fn install_unsupported_os_arch_and_missing_artifact_abort() -> TestResult {
    let dir = TempDir::new("errors")?;
    let home = dir.path().join("home");
    let bindir = dir.path().join("bin");
    fs::create_dir_all(&home)?;
    let srv = MockReleaseServer::start(HashMap::new())?;

    let mut env = base_env(&home, &bindir, &srv.base_url);
    env[1].1 = "windows".to_string();
    let (out, code) = run_installer("bash", &env, &[])?;
    assert_ne!(code, 0);
    assert!(out.contains("unsupported operating system"), "{out}");

    let mut env = base_env(&home, &bindir, &srv.base_url);
    env[2].1 = "ppc64le".to_string();
    let (out, code) = run_installer("bash", &env, &[])?;
    assert_ne!(code, 0);
    assert!(out.contains("unsupported architecture"), "{out}");

    let (out, code) = run_installer("bash", &base_env(&home, &bindir, &srv.base_url), &[])?;
    assert_ne!(code, 0);
    assert!(out.contains("cannot download checksums"), "{out}");
    assert!(!bindir.join("tether").exists());
    Ok(())
}

#[test]
fn uninstall_keeps_state_unless_purged() -> TestResult {
    let dir = TempDir::new("uninstall")?;
    let home = dir.path().join("home");
    let bindir = dir.path().join("bin");
    let config_dir = home.join(".config").join("tether");
    let data_dir = home.join(".local").join("share").join("tether");
    fs::create_dir_all(&config_dir)?;
    fs::create_dir_all(&data_dir)?;
    fs::write(config_dir.join("ingest.token"), "deadbeef\n")?;
    fs::write(data_dir.join("tether.db"), "sqlite-placeholder")?;

    let routes = make_routes(dir.path(), "/download/v0.1.0", false, None)?;
    let srv = MockReleaseServer::start(routes)?;
    let mut env = base_env(&home, &bindir, &srv.base_url);
    env.push((
        "TETHER_UNIT_DIR",
        dir.path().join("units").to_string_lossy().into_owned(),
    ));

    let (out, code) = run_installer("bash", &env, &[])?;
    assert_eq!(code, 0, "install failed:\n{out}");

    let (out, code) = run_installer("bash", &env, &["--uninstall"])?;
    assert_eq!(code, 0, "uninstall failed:\n{out}");
    assert!(!bindir.join("tether").exists() && !bindir.join("tetherd").exists());
    assert!(config_dir.join("ingest.token").exists() && data_dir.join("tether.db").exists());
    assert!(!fs::read_to_string(home.join(".profile"))?.contains("tether installer"));

    let (out, code) = run_installer("bash", &env, &["--uninstall", "--purge"])?;
    assert_eq!(code, 0, "purge failed:\n{out}");
    assert!(!config_dir.exists() && !data_dir.exists());
    Ok(())
}

#[test]
fn service_install_verifies_unit_rewrites_execstart_and_enables_user_service() -> TestResult {
    let dir = TempDir::new("service")?;
    let home = dir.path().join("home");
    let bindir = dir.path().join("bin");
    let unitdir = dir.path().join("units");
    let fakebin = dir.path().join("fakebin");
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&fakebin)?;

    let calls_log = fakebin.join("systemctl.log");
    let fake_systemctl = fakebin.join("systemctl");
    fs::write(
        &fake_systemctl,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"{}\"\n",
            calls_log.display()
        ),
    )?;
    #[cfg(unix)]
    fs::set_permissions(&fake_systemctl, fs::Permissions::from_mode(0o755))?;

    let unit_src = fs::read(repo_root().join("packaging/tetherd.service"))?;
    let routes = make_routes(dir.path(), "/latest/download", false, Some(&unit_src))?;
    let srv = MockReleaseServer::start(routes)?;
    let mut env = base_env(&home, &bindir, &srv.base_url);
    env.push(("TETHER_UNIT_DIR", unitdir.to_string_lossy().into_owned()));
    env.push((
        "PATH",
        format!(
            "{}:{}",
            fakebin.display(),
            std::env::var("PATH").unwrap_or_default()
        ),
    ));

    let (out, code) = run_installer("bash", &env, &["--version", "latest", "--service"])?;
    assert_eq!(code, 0, "service install failed:\n{out}");

    let installed_unit = fs::read_to_string(unitdir.join("tetherd.service"))?;
    assert!(installed_unit.contains(&format!("ExecStart={}/tetherd", bindir.display())));
    let calls = fs::read_to_string(&calls_log)?;
    assert!(
        calls.contains("--user daemon-reload")
            && calls.contains("--user enable --now tetherd.service")
    );
    Ok(())
}

//! Conexión con macOS y con herramientas externas.

use crate::clean::System;
use crate::rules::Action;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSFileManager, NSString, NSURL};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::sync::Once;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Por qué no terminó un comando.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    Spawn(String),
    Timeout,
    Cancelled,
}

pub struct Output {
    pub ok: bool,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

/// Grupo del comando cancelable en marcha, para no dejarlo huérfano al salir de la app.
static ACTIVE: AtomicI32 = AtomicI32::new(0);

extern "C" fn kill_active() {
    let group = ACTIVE.swap(0, Relaxed);
    if group > 0 {
        // SAFETY: es el grupo que creó `exec`, y se pone a cero antes de recogerlo.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
}

/// Ejecuta un comando con límite de tiempo y, si se pide, con entrada y cancelación.
pub fn exec(mut cmd: Command, input: Option<String>, limit: Duration, cancel: Option<&AtomicBool>) -> Result<Output, Stop> {
    let mut child = cmd
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| Stop::Spawn(e.to_string()))?;
    if cancel.is_some() {
        static HOOK: Once = Once::new();
        // SAFETY: registra una función sin argumentos que vive todo el programa.
        HOOK.call_once(|| unsafe {
            libc::atexit(kill_active);
        });
        ACTIVE.store(child.id() as i32, Relaxed);
    }
    if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
        // En otro hilo: el proceso puede no leer su entrada.
        std::thread::spawn(move || pipe.write_all(text.as_bytes()));
    }
    let out = collect(child.stdout.take().unwrap());
    let err = collect(child.stderr.take().unwrap());
    let start = Instant::now();
    let status = loop {
        let cancelled = cancel.is_some_and(|c| c.load(Relaxed));
        match child.try_wait() {
            Ok(Some(s)) => {
                if cancel.is_some() {
                    ACTIVE.store(0, Relaxed);
                }
                break s;
            }
            Ok(None) if !cancelled && start.elapsed() < limit => std::thread::sleep(Duration::from_millis(30)),
            _ => {
                // SAFETY: el grupo lo creó `process_group(0)` y el hijo aún no se ha recogido.
                unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
                if cancel.is_some() {
                    ACTIVE.store(0, Relaxed);
                }
                let _ = child.wait();
                return Err(if cancelled { Stop::Cancelled } else { Stop::Timeout });
            }
        }
    };
    // Un proceso hijo puede dejar la salida abierta: tampoco se le espera.
    let left = || limit.saturating_sub(start.elapsed()).clamp(Duration::from_millis(200), Duration::from_secs(5));
    let out = out.recv_timeout(left()).map_err(|_| Stop::Timeout)?;
    let err = err.recv_timeout(left()).unwrap_or_default();
    Ok(Output { ok: status.success(), out, err })
}

/// Ejecuta un comando con límite de tiempo: Docker puede quedarse colgado.
pub fn run(program: &Path, args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut cmd = Command::new(program);
    cmd.args(args).env_remove("DOCKER_CONTEXT").env_remove("DOCKER_HOST").env_remove("BUILDX_BUILDER");
    match exec(cmd, None, limit, None) {
        Ok(o) if o.ok => Ok(o.out),
        Ok(o) => {
            let msg = String::from_utf8_lossy(&o.err);
            Err(format!("{name}: {}", msg.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("error desconocido")))
        }
        Err(Stop::Spawn(e)) => Err(format!("No se pudo ejecutar {name}: {e}")),
        Err(_) => Err(format!("{name} no respondió a tiempo.")),
    }
}

fn collect(mut from: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut b = vec![];
        let _ = from.read_to_end(&mut b);
        let _ = tx.send(b);
    });
    rx
}

/// Las apps de macOS no heredan el PATH de la terminal.
pub fn docker() -> Option<PathBuf> {
    ["/usr/local/bin/docker", "/opt/homebrew/bin/docker", "/Applications/Docker.app/Contents/Resources/bin/docker"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

/// Ejecuta Docker contra el motor de esta Mac, sea cual sea el contexto activo:
/// el usuario puede tener seleccionado un servidor remoto.
pub fn docker_run(args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let docker = docker().ok_or("Docker no está instalado.")?;
    let home = std::env::home_dir().unwrap_or_default();
    let socket = [home.join(".docker/run/docker.sock"), PathBuf::from("/var/run/docker.sock")]
        .into_iter()
        .find(|p| p.exists())
        .ok_or("Docker no está abierto.")?;
    let host = format!("unix://{}", socket.display());
    let mut all = vec!["-H", &host];
    all.extend(args);
    run(&docker, &all, limit)
}

/// ¿macOS trata esta carpeta como un único documento?
pub fn is_package(path: &Path) -> bool {
    path.to_str().is_some_and(|p| NSWorkspace::sharedWorkspace().isFilePackageAtPath(&NSString::from_str(p)))
}

pub fn bundle_id(app: &Path) -> Option<String> {
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(app.to_str()?))?;
    bundle.bundleIdentifier().map(|s| s.to_string()).filter(|s| !s.is_empty())
}

/// Todas las copias de una app que macOS conoce, estén donde estén.
pub fn apps_with_id(id: &str) -> Vec<PathBuf> {
    let urls = NSWorkspace::sharedWorkspace().URLsForApplicationsWithBundleIdentifier(&NSString::from_str(id));
    urls.iter().filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect()
}

unsafe extern "C" {
    fn setiopolicy_np(iotype: libc::c_int, scope: libc::c_int, policy: libc::c_int) -> libc::c_int;
}

/// Leer archivos para compararlos no debe hacer que parezcan usados hoy.
pub fn keep_access_times() {
    const VFS_ATIME_UPDATES: libc::c_int = 2;
    const SCOPE_PROCESS: libc::c_int = 0;
    const OFF: libc::c_int = 1;
    // Tampoco debe descargar archivos que solo están en iCloud.
    const VFS_MATERIALIZE_DATALESS: libc::c_int = 3;
    // SAFETY: solo recibe enteros; un fallo deja el comportamiento normal.
    unsafe {
        setiopolicy_np(VFS_ATIME_UPDATES, SCOPE_PROCESS, OFF);
        setiopolicy_np(VFS_MATERIALIZE_DATALESS, SCOPE_PROCESS, OFF);
    }
}

/// Identificador que comparten las copias APFS que no ocupan espacio propio.
pub fn clone_id(path: &Path) -> Option<u64> {
    #[repr(C, packed(4))]
    struct Reply {
        len: u32,
        id: u64,
    }
    let path = std::ffi::CString::new(path.to_str()?).ok()?;
    // SAFETY: `attrlist` admite ceros, y `Reply` tiene la forma que devuelve el
    // sistema al pedir solo el identificador de clon.
    unsafe {
        let mut want: libc::attrlist = std::mem::zeroed();
        want.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        want.forkattr = libc::ATTR_CMNEXT_CLONEID;
        let mut reply = Reply { len: 0, id: 0 };
        let size = std::mem::size_of::<Reply>();
        let flags = libc::FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW;
        let r = libc::getattrlist(
            path.as_ptr(),
            (&raw mut want).cast(),
            (&raw mut reply).cast(),
            size,
            flags as _,
        );
        (r == 0 && reply.len as usize == size && reply.id != 0).then_some(reply.id)
    }
}

pub fn xcrun(args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    run(Path::new("/usr/bin/xcrun"), args, limit)
}

/// ¿Escritorio y Documentos se sincronizan con iCloud? Ante la duda, sí.
pub fn icloud_synced() -> bool {
    ["FXICloudDriveDesktop", "FXICloudDriveDocuments"].iter().any(|key| {
        icloud_on(run(Path::new("/usr/bin/defaults"), &["read", "com.apple.finder", key], Duration::from_secs(5)))
    })
}

fn icloud_on(read: Result<Vec<u8>, String>) -> bool {
    match read {
        Ok(v) => String::from_utf8_lossy(&v).trim() != "0",
        Err(e) => !(e.contains("Could not find key") || e.contains("does not exist")),
    }
}

/// Identificadores y nombres de apps abiertas, y nombres de procesos, en minúsculas.
pub fn running() -> Vec<String> {
    let mut all = vec![];
    for app in NSWorkspace::sharedWorkspace().runningApplications().iter() {
        all.extend(app.bundleIdentifier().map(|s| s.to_string().to_lowercase()));
        all.extend(app.localizedName().map(|s| s.to_string().to_lowercase()));
    }
    if let Ok(out) = run(Path::new("/bin/ps"), &["-axco", "comm="], Duration::from_secs(5)) {
        all.extend(String::from_utf8_lossy(&out).lines().map(|l| l.trim().to_lowercase()));
    }
    // Paquetes con algún proceso en marcha, incluidos los ayudantes sin ventana.
    if let Ok(out) = run(Path::new("/bin/ps"), &["-axo", "comm="], Duration::from_secs(5)) {
        for line in String::from_utf8_lossy(&out).lines() {
            let bundles = Path::new(line.trim()).ancestors().filter(|p| p.extension().is_some_and(|e| e == "app"));
            all.extend(bundles.map(|p| p.to_string_lossy().to_lowercase()));
        }
    }
    all.sort();
    all.dedup();
    all
}

pub fn is_running_app(running: &[String], app: &Path) -> bool {
    running.contains(&app.to_string_lossy().to_lowercase())
}

/// ¿Alguna app o proceso abierto corresponde a esta dueña de caché?
pub fn is_running(running: &[String], owner: &str) -> bool {
    let owner = owner.to_lowercase();
    let owner = match owner.as_str() {
        "bravesoftware" => "brave browser",
        o => o,
    };
    // Herramientas que se ejecutan con otro nombre.
    let aliases: &[&str] = match owner {
        "xcode" => &["xcodebuild", "swift-build", "swift-package"],
        "gradle" => &["java"],
        "brew" => &["ruby"],
        _ => &[],
    };
    running.iter().any(|r| {
        aliases.contains(&r.as_str()) ||
        r == owner
            || r.starts_with(&format!("{owner} "))
            // Ayudantes: `com.foo.app.helper`.
            || (owner.split('.').count() > 2 && r.starts_with(&format!("{owner}.")))
            || (r.contains('.') && (owner.starts_with(&format!("{r}.")) || r.split('.').skip(1).any(|s| s == owner)))
    })
}

pub fn reveal(path: &Path) {
    if let Ok(mut c) = Command::new("/usr/bin/open").arg("-R").arg(path).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

pub fn open_disk_access() {
    open("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
}

/// Abre la página de Hypernetics en el navegador.
pub fn open_site() {
    open("https://hypernetics.com.mx");
}

fn open(url: &str) {
    if let Ok(mut c) = Command::new("/usr/bin/open").arg(url).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

/// Implementación real; las pruebas usan otra.
pub struct Mac;

impl System for Mac {
    fn trash(&self, path: &Path) -> Result<(), String> {
        let path = path.to_str().ok_or("Nombre de archivo no válido.")?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|e| e.localizedDescription().to_string())
    }

    fn act(&self, action: &Action) -> Result<(), String> {
        let long = Duration::from_secs(600);
        match action {
            Action::DockerImage { id, refs } => {
                // Una etiqueta puede apuntar ahora a otra imagen. Sin «-f», Docker se
                // niega a borrar las que use un contenedor.
                for r in refs.iter().filter(|r| *r != id) {
                    let now = docker_run(&["image", "inspect", "--format", "{{.Id}}", r], Duration::from_secs(20))?;
                    if String::from_utf8_lossy(&now).trim() != id {
                        return Err(format!("{r} cambió después de la revisión."));
                    }
                }
                let mut args = vec!["image", "rm"];
                args.extend(refs.iter().map(String::as_str));
                docker_run(&args, long)
            }
            Action::DockerCache => docker_run(&["buildx", "prune", "--builder", "default", "-a", "-f"], long),
            Action::SimRuntime(id) => xcrun(&["simctl", "runtime", "delete", id], long),
            Action::EmptyTrash => run(
                Path::new("/usr/bin/osascript"),
                &["-e", "with timeout of 600 seconds\ntell application \"Finder\" to empty trash\nend timeout"],
                long,
            ),
        }
        .map(|_| ())
        .map_err(|e| if e.contains("a tiempo") { format!("{e} Puede que termine igualmente: compruébalo más tarde.") } else { e })
    }

    fn running(&self) -> Vec<String> {
        running()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hung_command_times_out() {
        let t = Instant::now();
        let r = run(Path::new("/bin/sh"), &["-c", "sleep 20 & sleep 20"], Duration::from_millis(200));
        assert!(r.unwrap_err().contains("no respondió"));
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    /// Usa la Papelera real, con un archivo creado aquí: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn real_trash_moves_file() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("prueba de Hypernetics Cleaner.txt");
        std::fs::write(&f, "prueba").unwrap();
        Mac.trash(&f).unwrap();
        assert!(!f.exists());
        assert!(Mac.trash(&f).is_err());
    }

    #[test]
    fn leftover_child_does_not_block() {
        let t = Instant::now();
        assert!(run(Path::new("/bin/sh"), &["-c", "sleep 5 &"], Duration::from_millis(200)).is_err());
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn icloud_check_fails_closed() {
        assert!(!icloud_on(Ok(b"0\n".to_vec())));
        assert!(icloud_on(Ok(b"1\n".to_vec())));
        assert!(!icloud_on(Err("defaults: Error: Could not find key 'X' in domain 'Y'.".into())));
        assert!(!icloud_on(Err("The domain/default pair of (a, b) does not exist".into())));
        assert!(icloud_on(Err("defaults no respondió a tiempo.".into())));
    }

    #[test]
    fn matches_owners() {
        assert!(is_running(&["java".into()], "gradle") && is_running(&["xcodebuild".into()], "Xcode"));
        let r: Vec<String> =
            ["google chrome", "com.google.chrome", "brave browser", "com.microsoft.vscode", "uv"].map(String::from).into();
        for o in ["Google", "BraveSoftware", "com.microsoft.VSCode", "com.microsoft.VSCode.ShipIt", "uv"] {
            assert!(is_running(&r, o), "{o}");
        }
        for o in ["Homebrew", "com.microsoft.Word", "com", "Yarn"] {
            assert!(!is_running(&r, o), "{o}");
        }
    }
}

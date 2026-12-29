use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Space {
    pub total: u64,
    pub free: u64,
}

impl Space {
    pub fn used(self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

pub fn space(path: &Path) -> Option<Space> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` termina en NUL y `st` es un búfer válido del tipo esperado.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let block = st.f_frsize;
    Some(Space { total: st.f_blocks as u64 * block, free: st.f_bavail as u64 * block })
}

/// Tamaño legible en unidades decimales, como Finder.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 999.5 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u < 2 || v >= 99.95 { format!("{v:.0} {}", UNITS[u]) } else { format!("{v:.1} {}", UNITS[u]) }
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Fecha local `dd/mm/aaaa hh:mm`.
pub fn date(at: u64) -> String {
    let t = at as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: ambos punteros son válidos durante la llamada.
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!(
        "{:02}/{:02}/{} {:02}:{:02}",
        tm.tm_mday,
        tm.tm_mon + 1,
        tm.tm_year + 1900,
        tm.tm_hour,
        tm.tm_min
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(999_600), "1.0 MB");
        assert_eq!(human(17_200_000_000), "17.2 GB");
        assert_eq!(human(460_000_000_000), "460 GB");
    }

    #[test]
    fn reads_space() {
        let s = space(Path::new("/")).unwrap();
        assert!(s.total > s.free && s.free > 0);
    }
}

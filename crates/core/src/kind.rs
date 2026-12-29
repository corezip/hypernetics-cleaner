use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Video,
    Image,
    Audio,
    Document,
    Archive,
    Code,
    App,
    Disk,
    Cache,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Video,
        Kind::Image,
        Kind::Audio,
        Kind::Document,
        Kind::Archive,
        Kind::Code,
        Kind::App,
        Kind::Disk,
        Kind::Cache,
        Kind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Video => "Vídeo",
            Kind::Image => "Imágenes",
            Kind::Audio => "Audio",
            Kind::Document => "Documentos",
            Kind::Archive => "Comprimidos e instaladores",
            Kind::Code => "Código",
            Kind::App => "Apps",
            Kind::Disk => "Discos y máquinas virtuales",
            Kind::Cache => "Cachés",
            Kind::Other => "Otros",
        }
    }

    /// Tipo que una carpeta impone a todo su contenido.
    pub fn of_dir(name: &str) -> Option<Kind> {
        let n = name.to_ascii_lowercase();
        match n.as_str() {
            "caches" | ".cache" | "deriveddata" | "_cacache" | "cache.noindex" => Some(Kind::Cache),
            "node_modules" | ".git" => Some(Kind::Code),
            _ if n.ends_with(".app") => Some(Kind::App),
            _ if n.ends_with(".photoslibrary") => Some(Kind::Image),
            _ => None,
        }
    }

    pub fn of_file(name: &str) -> Kind {
        if name == "Docker.raw" {
            return Kind::Disk;
        }
        let ext = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
            _ => return Kind::Other,
        };
        match ext.as_str() {
            "mp4" | "mov" | "mkv" | "avi" | "m4v" | "webm" | "wmv" | "mpg" | "braw" => Kind::Video,
            "jpg" | "jpeg" | "png" | "heic" | "gif" | "tif" | "tiff" | "webp" | "psd" | "raw"
            | "dng" | "cr2" | "arw" | "svg" | "ai" => Kind::Image,
            "mp3" | "wav" | "aac" | "flac" | "m4a" | "aif" | "aiff" | "ogg" => Kind::Audio,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "pages"
            | "numbers" | "key" | "epub" | "csv" => Kind::Document,
            "zip" | "rar" | "7z" | "gz" | "tgz" | "xz" | "bz2" | "zst" | "tar" | "dmg" | "pkg"
            | "xip" | "iso" => Kind::Archive,
            "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "go" | "java" | "kt" | "swift" | "c"
            | "h" | "cpp" | "hpp" | "cs" | "rb" | "php" | "html" | "css" | "json" | "rlib"
            | "rmeta" | "o" | "a" | "dylib" | "so" | "wasm" | "map" | "class" | "jar" | "pack" => {
                Kind::Code
            }
            "vmdk" | "qcow2" | "vdi" | "vhd" | "vhdx" | "sparseimage" | "img" => Kind::Disk,
            _ => Kind::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension_and_folder() {
        assert_eq!(Kind::of_file("a.MOV"), Kind::Video);
        assert_eq!(Kind::of_file(".zip"), Kind::Other);
        assert_eq!(Kind::of_file("sin_extension"), Kind::Other);
        assert_eq!(Kind::of_dir("Xcode.app"), Some(Kind::App));
        assert_eq!(Kind::of_dir("Caches"), Some(Kind::Cache));
        assert_eq!(Kind::of_dir("src"), None);
    }
}

//! Plugin discovery boundary. Loading a binary alone does not make an arbitrary plugin callable.
use libloading::Library;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginFormat {
    Vst3,
    Clap,
    Vst2,
}
#[derive(Clone, Debug)]
pub struct PluginDescriptor {
    pub name: String,
    pub format: PluginFormat,
    pub path: PathBuf,
}
pub struct LoadedModule {
    pub descriptor: PluginDescriptor,
    _library: Library,
}
pub trait AudioPlugin: Send {
    fn process(&mut self, input: &[f32], output: &mut [f32], events: &[MidiEvent]);
}
#[derive(Clone, Copy, Debug)]
pub struct MidiEvent {
    pub offset: u32,
    pub data: [u8; 3],
}
pub fn scan_system_paths() -> Vec<PluginDescriptor> {
    let mut paths = Vec::new();
    #[cfg(target_os = "windows")]
    {
        paths.extend([
            PathBuf::from(r"C:\Program Files\Common Files\VST3"),
            PathBuf::from(r"C:\Program Files\Common Files\CLAP"),
        ]);
    }
    #[cfg(target_os = "linux")]
    {
        paths.extend([
            PathBuf::from("/usr/lib/vst3"),
            PathBuf::from("/usr/local/lib/vst3"),
            PathBuf::from("/usr/lib/clap"),
            PathBuf::from("/usr/local/lib/clap"),
        ]);
    }
    scan_paths(&paths)
}
pub fn scan_paths(paths: &[PathBuf]) -> Vec<PluginDescriptor> {
    let mut found = Vec::new();
    for root in paths {
        visit(root, &mut found, 0);
    }
    found
}
fn visit(path: &Path, out: &mut Vec<PluginDescriptor>, depth: usize) {
    if depth > 5 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let ext = p
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        // On Windows a VST3 plugin is commonly a directory bundle ending in .vst3.
        // Treat that bundle as one plugin instead of descending into its implementation DLL.
        if ext == "vst3" && p.is_dir() {
            out.push(PluginDescriptor {
                name: p
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format: PluginFormat::Vst3,
                path: p,
            });
            continue;
        }
        if p.is_dir() {
            visit(&p, out, depth + 1);
            continue;
        }
        let format = match ext.as_str() {
            "clap" => Some(PluginFormat::Clap),
            "dll"
                if !p.to_string_lossy().to_ascii_lowercase().contains(".vst3")
                    && p.to_string_lossy().to_ascii_lowercase().contains("vst") =>
            {
                Some(PluginFormat::Vst2)
            }
            "vst3" => Some(PluginFormat::Vst3),
            _ => None,
        };
        if let Some(format) = format {
            out.push(PluginDescriptor {
                name: p
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format,
                path: p,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_recognizes_clap_and_vst3_bundles_without_listing_bundle_dlls() {
        let root = std::env::temp_dir().join(format!(
            "hju-plugin-scan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bundle = root.join("Surge XT.vst3");
        std::fs::create_dir_all(bundle.join("Contents/x86_64-win")).unwrap();
        std::fs::write(bundle.join("Contents/x86_64-win/Surge.vst3"), b"fixture").unwrap();
        std::fs::write(root.join("Basic Synth.clap"), b"fixture").unwrap();

        let found = scan_paths(std::slice::from_ref(&root));
        assert!(found
            .iter()
            .any(|p| p.name == "Surge XT" && p.format == PluginFormat::Vst3));
        assert!(found
            .iter()
            .any(|p| p.name == "Basic Synth" && p.format == PluginFormat::Clap));
        assert_eq!(
            found
                .iter()
                .filter(|p| p.format == PluginFormat::Vst3)
                .count(),
            1
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
/// Loads a discovered module while retaining its lifetime. A dedicated format adapter must
/// resolve the factory, lifecycle, threading and ABI contracts before processing audio.
pub fn load_module(descriptor: PluginDescriptor) -> Result<Arc<LoadedModule>, String> {
    let lib = unsafe { Library::new(&descriptor.path) }.map_err(|e| e.to_string())?;
    Ok(Arc::new(LoadedModule {
        descriptor,
        _library: lib,
    }))
}


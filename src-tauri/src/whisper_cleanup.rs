//! Cleanup for the Whisper assets installed by earlier LoTT versions.

use crate::ggml_speech::GGML_MODEL_FILES;
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

// Libraries in this list are eligible only inside the dedicated Whisper bin
// directory. DLLs elsewhere, the Vulkan loader, and other engines are shared.
const ENGINE_FILES: &[&str] = &[
    "BUILD_INFO.txt",
    "LICENSE-whisper.cpp.txt",
    "bin/whisper-cli",
    "bin/whisper-cli.exe",
    "bin/LICENSE-libgomp.txt",
    "bin/libgomp.so.1",
    "bin/concrt140.dll",
    "bin/msvcp140.dll",
    "bin/msvcp140_1.dll",
    "bin/msvcp140_2.dll",
    "bin/msvcp140_atomic_wait.dll",
    "bin/msvcp140_codecvt_ids.dll",
    "bin/vccorlib140.dll",
    "bin/vcomp140.dll",
    "bin/vcruntime140.dll",
    "bin/vcruntime140_1.dll",
    "bin/vcruntime140_threads.dll",
];

#[derive(Debug)]
pub(super) struct Asset {
    root: PathBuf,
    relative: PathBuf,
    canonical: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Outcome {
    pub removed: usize,
    pub remaining: usize,
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn regular_asset(root: &Path, relative: &Path) -> Option<(PathBuf, Metadata)> {
    let root_meta = fs::symlink_metadata(root).ok()?;
    if !root.is_absolute() || !root_meta.is_dir() || is_link(&root_meta) {
        return None;
    }
    let canonical_root = root.canonicalize().ok()?;
    let mut current = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(Component::Normal(part)) = parts.next() {
        current.push(part);
        let metadata = fs::symlink_metadata(&current).ok()?;
        if is_link(&metadata) {
            return None;
        }
        if parts.peek().is_none() && metadata.is_file() {
            let canonical = current.canonicalize().ok()?;
            return (canonical == canonical_root.join(relative)).then_some((canonical, metadata));
        }
        if !metadata.is_dir() {
            return None;
        }
    }
    None
}

pub(super) fn collect(models_root: &Path, engine_roots: &[PathBuf]) -> Vec<Asset> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |root: &Path, relative: PathBuf| {
        if let Some((canonical, metadata)) = regular_asset(root, &relative) {
            if seen.insert(canonical.clone()) {
                found.push(Asset {
                    root: root.into(),
                    relative,
                    canonical,
                    len: metadata.len(),
                    modified: metadata.modified().ok(),
                });
            }
        }
    };
    for model in GGML_MODEL_FILES.iter().filter(|model| model.component == "whisper_turbo") {
        add(models_root, Path::new(model.subdir).join(model.file));
        add(models_root, Path::new(model.subdir).join(format!("{}.part", model.file)));
    }
    for root in engine_roots {
        for file in ENGINE_FILES {
            add(root, Path::new("whisper").join(file));
        }
    }
    found
}

pub(super) fn bytes(assets: &[Asset]) -> u64 {
    assets.iter().fold(0_u64, |sum, asset| sum.saturating_add(asset.len))
}

pub(super) fn format_size_gb(bytes: u64) -> String {
    // Round down to avoid overstating space that can be recovered.
    let tenths = bytes / 100_000_000;
    if tenths == 0 && bytes > 0 {
        "0.1 GB 未満".into()
    } else {
        format!("約 {}.{} GB", tenths / 10, tenths % 10)
    }
}

pub(super) fn remove(assets: &[Asset]) -> Outcome {
    let mut outcome = Outcome::default();
    for asset in assets {
        let unchanged = regular_asset(&asset.root, &asset.relative).is_some_and(|(path, metadata)| {
            path == asset.canonical
                && metadata.len() == asset.len
                && metadata.modified().ok() == asset.modified
        });
        if unchanged && fs::remove_file(&asset.canonical).is_ok() {
            outcome.removed += 1;
        } else if !matches!(
            fs::symlink_metadata(asset.root.join(&asset.relative)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        ) {
            outcome.remaining += 1;
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(crate::private_temp_name("whisper-cleanup-test"));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, relative: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"fixture").unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn displays_recoverable_space_in_gb() {
        assert_eq!(format_size_gb(1_768_100_000), "約 1.7 GB");
        assert_eq!(format_size_gb(12_000_000), "0.1 GB 未満");
    }

    #[test]
    fn startup_requires_cohere_and_nemo_after_whisper_cleanup() {
        let fixture = Fixture::new();
        let models = fixture.0.join("models");
        let engines = fixture.0.join("speech-engines");
        let mut paths = crate::ggml_speech::GgmlSpeechPaths::resolve(&engines, &models);
        paths.cohere_cli = fixture.write("speech-engines/cohere/bin/lott-cohere");
        paths.nemo_speech = fixture.write("speech-engines/nemo/bin/nemo-speech");
        paths.whisper_cli = fixture.write("speech-engines/whisper/bin/whisper-cli");
        assert!(paths.missing_runtime_engines().is_empty());

        let outcome = remove(&collect(&models, &[engines]));
        assert_eq!(outcome, Outcome { removed: 1, remaining: 0 });
        assert!(!paths.whisper_cli.exists());
        assert!(paths.missing_runtime_engines().is_empty());

        fs::remove_file(&paths.cohere_cli).unwrap();
        assert_eq!(paths.missing_runtime_engines(), vec![paths.cohere_cli.as_path()]);
    }

    #[test]
    fn cleanup_only_removes_known_whisper_files_and_excludes_changes_after_confirmation() {
        let fixture = Fixture::new();
        let removable = [
            fixture.write("models/whisper-ggml/ggml-large-v3-turbo.bin"),
            fixture.write("models/whisper-ggml/ggml-silero-v6.2.0.bin.part"),
            fixture.write("speech-engines/whisper/bin/whisper-cli.exe"),
            fixture.write("speech-engines/whisper/bin/vcruntime140.dll"),
        ];
        let preserved = [
            fixture.write("models/cohere-transcribe-2.0/cohere-transcribe-2.0-Q8_0.gguf"),
            fixture.write("models/nemotron-3-diarization/Nemotron-3-Diarization.q8_0.gguf"),
            fixture.write("speech-engines/cohere/bin/vcruntime140.dll"),
            fixture.write("speech-engines/vulkan-loader/libvulkan.so.1"),
            fixture.write("speech-engines/whisper/recording.wav"),
        ];
        let models = fixture.0.join("models");
        let engine = fixture.0.join("speech-engines");
        let assets = collect(&models, &[engine.clone(), engine.clone()]);
        assert_eq!(assets.len(), 4);
        assert!(removable.iter().chain(&preserved).all(|path| path.is_file()));

        fs::write(&removable[0], b"replacement file").unwrap();
        assert_eq!(remove(&assets), Outcome { removed: 3, remaining: 1 });
        assert!(removable[0].is_file());
        assert!(removable[1..].iter().all(|path| !path.exists()));
        assert!(preserved.iter().all(|path| path.is_file()));
        assert_eq!(collect(&models, &[engine]).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_does_not_follow_linked_whisper_directories_or_files() {
        let fixture = Fixture::new();
        let model = fixture.write("other/ggml-large-v3-turbo.bin");
        let models = fixture.0.join("models");
        fs::create_dir(&models).unwrap();
        std::os::unix::fs::symlink(fixture.0.join("other"), models.join("whisper-ggml")).unwrap();
        let engine = fixture.0.join("speech-engines");
        let bin = engine.join("whisper/bin");
        fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&model, bin.join("whisper-cli")).unwrap();
        assert!(collect(&models, &[engine]).is_empty());
        assert!(model.is_file());
    }
}

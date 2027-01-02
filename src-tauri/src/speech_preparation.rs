//! Prepare the private WAV and Cohere session before the user starts recognition.
use super::*;
use std::io::Write;
use std::sync::{mpsc, Condvar, Weak};

const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
static PENDING: Mutex<Option<Arc<Job>>> = Mutex::new(None);

struct TranscriptionPid;

impl TranscriptionPid {
    fn register(child: &Mutex<Child>) -> Self {
        set_running_pid(RunningTaskKind::Transcription, child.lock().unwrap().id());
        Self
    }
}

impl Drop for TranscriptionPid {
    fn drop(&mut self) {
        clear_running_pid(RunningTaskKind::Transcription);
    }
}

/// Headless integration entry for synthetic audio, compiled only in the test binary.
#[cfg(test)]
pub(super) fn test_prepared_cpu_audio(
    paths: &GgmlSpeechPaths,
    wav: &Path,
    temp: PathBuf,
) -> Result<Value, String> {
    let key = Key::new(
        paths,
        wav.to_str().ok_or("test WAV path")?,
        "cpu",
        ggml_speech::COHERE_COMPONENT,
        "ja",
        None,
        None,
        true,
    )?;
    let mut prepared = Prepared::build_in(paths, key, temp, None, |_, _| Ok(wav.to_path_buf()))?;
    let output = prepared.run(|_| {})?;
    if !output.status.success() {
        return Err(privacy_guard::output_error(
            "事前準備経由の文字起こしに失敗しました",
            output.status.code(),
            output.stdout.len(),
            output.stderr.len(),
        ));
    }
    let json = fs::read(&prepared.out_json).map_err(|e| e.to_string())?;
    serde_json::from_slice(&json).map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    canonical: PathBuf,
    len: u64,
    modified: std::time::SystemTime,
}

impl FileStamp {
    fn read(path: &Path) -> Result<Self, String> {
        let canonical = fs::canonicalize(path).map_err(|_| "準備するファイルが見つかりません。")?;
        let metadata =
            fs::metadata(&canonical).map_err(|_| "準備するファイルを確認できません。")?;
        if !metadata.is_file() {
            return Err("音声・モデルにはファイルを指定してください。".into());
        }
        Ok(Self {
            path: path.to_path_buf(),
            canonical,
            len: metadata.len(),
            modified: metadata
                .modified()
                .map_err(|_| "ファイルの更新日時を確認できません。")?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Key {
    files: Vec<FileStamp>, // audio, model, CLI
    device: String,
    model: String,
    language: String,
    gpu_uuid: Option<String>,
    audio_preprocess: String,
    keep_fillers: bool,
}

impl Key {
    pub(super) fn new(
        paths: &GgmlSpeechPaths,
        audio: &str,
        device: &str,
        model: &str,
        language: &str,
        gpu_uuid: Option<&str>,
        audio_preprocess: Option<&str>,
        keep_fillers: bool,
    ) -> Result<Self, String> {
        if !matches!(model, ggml_speech::COHERE_COMPONENT | "turbo") {
            return Err("未対応の文字起こしモデルです。".into());
        }
        Ok(Self {
            files: [Path::new(audio), &paths.cohere_model, &paths.cohere_cli]
                .into_iter()
                .map(FileStamp::read)
                .collect::<Result<_, _>>()?,
            device: device.into(),
            model: ggml_speech::COHERE_COMPONENT.into(),
            language: normalize_transcription_language(Some(language))?,
            gpu_uuid: gpu_uuid.filter(|v| !v.is_empty()).map(str::to_owned),
            audio_preprocess: normalized_audio_preprocess(audio_preprocess).into(),
            keep_fillers,
        })
    }

    fn is_current(&self) -> bool {
        self.files
            .iter()
            .all(|stamp| FileStamp::read(&stamp.path).as_ref() == Ok(stamp))
    }
}

/// Owns a child and drains both pipes even while it waits for start. A cancelled
/// job kills owned Child handles, never a potentially reused cached PID.
struct EngineProcess {
    child: Arc<Mutex<Child>>,
    stdout: Option<thread::JoinHandle<String>>,
    stderr: mpsc::Receiver<String>,
    stderr_thread: Option<thread::JoinHandle<()>>,
}

impl EngineProcess {
    fn spawn(mut cmd: Command, job: Option<&Job>, audio_stdin: bool) -> Result<Self, String> {
        apply_host_command_env(&mut cmd);
        apply_no_network_env(&mut cmd);
        apply_windows_no_window(&mut cmd);
        cmd.stdin(if audio_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("音声エンジンの起動に失敗しました: {e}"))?;
        assign_to_kill_on_close_job(&child);
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child = Arc::new(Mutex::new(child));
        let (sender, receiver) = mpsc::channel();
        let process = Self {
            child,
            stdout: Some(thread::spawn(move || {
                let mut buf = String::new();
                if let Some(mut pipe) = stdout {
                    let _ = pipe.read_to_string(&mut buf);
                }
                buf
            })),
            stderr: receiver,
            stderr_thread: Some(thread::spawn(move || {
                if let Some(pipe) = stderr {
                    for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                }
            })),
        };
        if let Some(job) = job {
            let mut children = job.children.lock().unwrap();
            children.push(Arc::downgrade(&process.child));
            if job.cancelled.load(Ordering::SeqCst) {
                let _ = process.child.lock().unwrap().kill();
            }
        }
        Ok(process)
    }

    fn finish(&mut self, mut on_line: impl FnMut(&str)) -> Result<SidecarExecResult, String> {
        let mut stderr = String::new();
        for line in &self.stderr {
            on_line(&line);
            stderr.push_str(&line);
            stderr.push('\n');
            if stderr.len() > 256 * 1024 {
                stderr = ggml_speech::tail_chars(&stderr, 64 * 1024);
            }
        }
        let status = self
            .child
            .lock()
            .unwrap()
            .wait()
            .map_err(|e| format!("音声エンジンの終了待機に失敗しました: {e}"))?;
        let stdout = self
            .stdout
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        Ok(SidecarExecResult {
            status,
            stdout,
            stderr,
        })
    }

    fn wait_for_cohere(&mut self, job: Option<&Job>) -> Result<bool, String> {
        let _pid = job.is_none().then(|| TranscriptionPid::register(&self.child));
        if job.is_none() && TRANSCRIPTION_CANCEL_REQUESTED.load(Ordering::SeqCst) {
            return Err("文字起こしを中止しました。".into());
        }
        let deadline = Instant::now() + IDLE_TIMEOUT;
        loop {
            match self
                .stderr
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(line) if line == "LOTT_COHERE_READY" => return Ok(true),
                Ok(_) if Instant::now() < deadline => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let status = self
                        .child
                        .lock()
                        .unwrap()
                        .wait()
                        .map_err(|_| "Cohere の終了状態を確認できません。")?;
                    if status.code() == Some(20) {
                        return Ok(false);
                    }
                    return Err(format!("Cohere の読み込みに失敗しました（終了コード {:?}）。モデルの検証や再取得をお試しください。", status.code()));
                }
                _ => return Err("Cohere の準備が時間内に完了しませんでした。".into()),
            }
        }
    }
}

impl Drop for EngineProcess {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.stdout.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

pub(super) struct Prepared {
    key: Key,
    process: EngineProcess, // dropped before the private files
    wav: PathBuf,
    model: PathBuf,
    engine: PathBuf,
    temp_dir: PathBuf,
    pub(super) out_json: PathBuf,
    pub(super) gpu: Option<gpu_select::VulkanDevice>,
    _files: TempFileGuard,
}

impl Prepared {
    fn build(
        app: &AppHandle,
        paths: &GgmlSpeechPaths,
        key: Key,
        job: Option<&Job>,
    ) -> Result<Self, String> {
        let temp_dir = private_llm_temp_dir(app)?;
        Self::build_in(paths, key, temp_dir, job, |key, files| {
            decode_audio_to_private_wav_with_job(
                app,
                key.files[0]
                    .path
                    .to_str()
                    .ok_or("音声のパスを確認できません。")?,
                files,
                audio_preprocess_filter(Some(&key.audio_preprocess)),
                job,
            )
        })
    }

    fn build_in(
        paths: &GgmlSpeechPaths,
        key: Key,
        temp_dir: PathBuf,
        job: Option<&Job>,
        decode: impl FnOnce(&Key, &mut TempFileGuard) -> Result<PathBuf, String>,
    ) -> Result<Self, String> {
        validate_cohere_model_once(&paths.cohere_model)?;
        let out_name = private_temp_name("ggml-asr");
        let out_json = temp_dir.join(format!("{out_name}.json"));
        let mut files = TempFileGuard::new();
        files.push(out_json.clone());
        let wav = decode(&key, &mut files)?;
        if job.is_some_and(|j| j.cancelled.load(Ordering::SeqCst)) {
            return Err("事前準備を中止しました。".into());
        }
        let gpu = (key.device != "cpu" && paths.cohere_backend() != Some("cpu"))
            .then(|| gpu_select::resolve_preferred(key.gpu_uuid.as_deref()))
            .flatten();
        let mut prepared = Self {
            process: Self::launch(
                &paths.cohere_cli,
                &paths.cohere_model,
                &temp_dir,
                &wav,
                &out_json,
                &key.language,
                gpu.as_ref(),
                job,
            )?,
            key,
            wav,
            model: paths.cohere_model.clone(),
            engine: paths.cohere_cli.clone(),
            temp_dir,
            out_json,
            gpu,
            _files: files,
        };
        if !prepared.process.wait_for_cohere(job)? {
            prepared.retry_cpu(job)?;
        }
        if !prepared.key.is_current() {
            return Err("準備中に音声またはモデルが変更されました。".into());
        }
        Ok(prepared)
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(
        engine: &Path,
        model: &Path,
        temp_dir: &Path,
        wav: &Path,
        output: &Path,
        language: &str,
        gpu: Option<&gpu_select::VulkanDevice>,
        job: Option<&Job>,
    ) -> Result<EngineProcess, String> {
        let mut cmd = Command::new(engine);
        cmd.current_dir(temp_dir)
            .arg(model)
            .arg(wav.file_name().ok_or("準備した音声の名前が不正です。")?)
            .arg(output.file_name().ok_or("出力ファイルの名前が不正です。")?)
            .arg(language)
            .arg(if gpu.is_some() { "vulkan" } else { "cpu" })
            .arg(gpu.map(|device| device.uuid.as_str()).unwrap_or(""))
            .arg(gpu.map(|device| device.name.as_str()).unwrap_or(""))
            .arg(
                thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4)
                    .min(8)
                    .to_string(),
            );
        EngineProcess::spawn(cmd, job, true)
    }

    pub(super) fn retry_cpu(&mut self, job: Option<&Job>) -> Result<(), String> {
        self.gpu = None;
        self.process = Self::launch(
            &self.engine,
            &self.model,
            &self.temp_dir,
            &self.wav,
            &self.out_json,
            &self.key.language,
            None,
            job,
        )?;
        if !self.process.wait_for_cohere(job)? {
            return Err("CPU で Cohere を準備できませんでした。".into());
        }
        Ok(())
    }

    pub(super) fn run(&mut self, on_line: impl FnMut(&str)) -> Result<SidecarExecResult, String> {
        let _pid = TranscriptionPid::register(&self.process.child);
        if TRANSCRIPTION_CANCEL_REQUESTED.load(Ordering::SeqCst) {
            return Ok(ggml_failure_result(
                "文字起こしを中止しました。".into(),
                None,
                String::new(),
            ));
        }
        if !self.key.is_current() {
            return Err("音声またはモデルが変更されました。再度開始してください。".into());
        }
        self.start_and_finish(on_line)
    }

    fn start_and_finish(&mut self, on_line: impl FnMut(&str)) -> Result<SidecarExecResult, String> {
        let mut stdin = self
            .process
            .child
            .lock()
            .unwrap()
            .stdin
            .take()
            .ok_or("Cohere の開始命令を送信できませんでした。")?;
        let started = stdin.write_all(b"start\n");
        drop(stdin);
        if started.is_err() {
            let _ = self.process.child.lock().unwrap().kill();
        }
        self.process.finish(on_line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum VoiceInputPhase {
    LoadingModel,
    Transcribing,
}

/// Microphone audio is already 16 kHz mono PCM, so no ffmpeg step is required.
pub(super) fn transcribe_voice_input(
    paths: &GgmlSpeechPaths,
    wav: &Path,
    temp_dir: PathBuf,
    device: &str,
    language: &str,
    mut on_phase: impl FnMut(VoiceInputPhase),
) -> Result<String, String> {
    on_phase(VoiceInputPhase::LoadingModel);
    let key = Key::new(
        paths,
        wav.to_str().ok_or("録音ファイルの場所を確認できません。")?,
        device,
        ggml_speech::COHERE_COMPONENT,
        language,
        None,
        None,
        true,
    )?;
    let mut prepared =
        Prepared::build_in(paths, key, temp_dir, None, |_, _| Ok(wav.to_path_buf()))?;
    on_phase(VoiceInputPhase::Transcribing);
    let mut exec = prepared.start_and_finish(|_| {})?;
    if exec.status.code() == Some(21) && prepared.gpu.is_some() {
        on_phase(VoiceInputPhase::LoadingModel);
        prepared.retry_cpu(None)?;
        on_phase(VoiceInputPhase::Transcribing);
        exec = prepared.start_and_finish(|_| {})?;
    }
    if !exec.status.success() {
        return Err(privacy_guard::output_error(
            "Cohere Q8 の音声入力に失敗しました",
            exec.status.code(),
            exec.stdout.len(),
            exec.stderr.len(),
        ));
    }
    let device = if prepared.gpu.is_some() { "vulkan" } else { "cpu" };
    let raw = read_cohere_output(&prepared.out_json)?;
    let (_, text) = cohere_output::convert(&raw, language, device)?;
    Ok(text)
}

pub(super) fn read_cohere_output(path: &Path) -> Result<Value, String> {
    const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
    let file = fs::File::open(path).map_err(|_| "Cohere の出力を読み込めませんでした。")?;
    if file.metadata().map_err(|_| "Cohere の出力を確認できませんでした。")?.len()
        > MAX_OUTPUT_BYTES
    {
        return Err("Cohere の出力が上限を超えました。".into());
    }
    serde_json::from_reader(BufReader::new(file))
        .map_err(|_| "Cohere の出力 JSON が不正です。".into())
}

struct State {
    ready: bool,
    claimed: bool,
    result: Option<Prepared>,
}

pub(super) struct Job {
    key: Key,
    cancelled: AtomicBool,
    children: Mutex<Vec<Weak<Mutex<Child>>>>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Job {
    fn new(key: Key) -> Arc<Self> {
        Arc::new(Self {
            key,
            cancelled: AtomicBool::new(false),
            children: Mutex::new(Vec::new()),
            state: Mutex::new(State {
                ready: false,
                claimed: false,
                result: None,
            }),
            changed: Condvar::new(),
        })
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        for child in self
            .children
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
        {
            let _ = child.lock().unwrap().kill();
        }
        self.changed.notify_all();
    }

    fn publish(&self, result: Option<Prepared>, idle_timeout: Duration) {
        let mut state = self.state.lock().unwrap();
        state.ready = true;
        state.result = result;
        self.changed.notify_all();
        let deadline = Instant::now() + idle_timeout;
        while !state.claimed && !self.cancelled.load(Ordering::SeqCst) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.cancel();
                break;
            }
            state = self.changed.wait_timeout(state, remaining).unwrap().0;
        }
        if self.cancelled.load(Ordering::SeqCst) {
            state.result.take();
        }
    }

    fn claim(&self) -> Result<Option<Prepared>, String> {
        let mut state = self.state.lock().unwrap();
        state.claimed = true;
        self.changed.notify_all();
        while !state.ready && !self.cancelled.load(Ordering::SeqCst) {
            if TRANSCRIPTION_CANCEL_REQUESTED.load(Ordering::SeqCst) {
                self.cancel();
            }
            state = self
                .changed
                .wait_timeout(state, Duration::from_millis(100))
                .unwrap()
                .0;
        }
        if TRANSCRIPTION_CANCEL_REQUESTED.load(Ordering::SeqCst) {
            self.cancel();
            return Err("文字起こしを中止しました。".into());
        }
        if self.cancelled.load(Ordering::SeqCst) {
            return Ok(None);
        }
        Ok(state.result.take())
    }
}

pub(super) fn discard() {
    let job = PENDING.lock().unwrap().take();
    if let Some(job) = job {
        job.cancel();
    }
}

pub(super) fn prepare(app: AppHandle, request: RunTranscriptionRequest) -> Result<(), String> {
    discard();
    if is_editor_build(&app)
        || TRANSCRIPTION_ACTIVE.load(Ordering::SeqCst)
        || DIARIZATION_ACTIVE.load(Ordering::SeqCst)
    {
        return Ok(());
    }
    let paths = resolve_ggml_speech_paths(&app)?;
    let device = request.device.as_deref().unwrap_or("cuda");
    if !matches!(device, "cpu" | "cuda") {
        return Err("未対応の実行デバイスです。".into());
    }
    let key = Key::new(
        &paths,
        &request.audio_path,
        device,
        request
            .model
            .as_deref()
            .unwrap_or(ggml_speech::COHERE_COMPONENT),
        request.language.as_deref().unwrap_or("ja"),
        request.ggml_gpu_uuid.as_deref(),
        request.audio_preprocess.as_deref(),
        true,
    )?;
    let job = Job::new(key.clone());
    let old = PENDING.lock().unwrap().replace(Arc::clone(&job));
    if let Some(old) = old {
        old.cancel();
    }
    thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Prepared::build(&app, &paths, key, Some(&job))
        }))
        .ok()
        .and_then(Result::ok);
        job.publish(result, IDLE_TIMEOUT);
    });
    Ok(())
}

pub(super) fn take(key: &Key) -> Result<Option<Prepared>, String> {
    let job = PENDING.lock().unwrap().take();
    let Some(job) = job else {
        return Ok(None);
    };
    if job.key != *key || !key.is_current() {
        job.cancel();
        return Ok(None);
    }
    let prepared = job.claim()?;
    if prepared.as_ref().is_some_and(|p| {
        !p.key.is_current()
            || p.process
                .child
                .lock()
                .unwrap()
                .try_wait()
                .ok()
                .flatten()
                .is_some()
    }) {
        return Ok(None);
    }
    Ok(prepared)
}

pub(super) fn build_now(
    app: &AppHandle,
    paths: &GgmlSpeechPaths,
    key: Key,
) -> Result<Prepared, String> {
    Prepared::build(app, paths, key, None)
}

/// Track ffmpeg too so reselection/expiry kills both speculative children.
pub(super) fn output_for_job(cmd: Command, job: &Job) -> Result<std::process::Output, String> {
    let mut process = EngineProcess::spawn(cmd, Some(job), false)?;
    let result = process.finish(|_| {})?;
    Ok(std::process::Output {
        status: result.status,
        stdout: result.stdout.into_bytes(),
        stderr: result.stderr.into_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    static CACHE_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct Fixture {
        dir: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let dir = env::temp_dir().join(private_temp_name("synthetic-preparation-test"));
            fs::create_dir(&dir).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            }
            Self { dir }
        }
        fn key(&self) -> Key {
            let path = self.dir.join("synthetic-input");
            fs::write(&path, b"synthetic audio placeholder").unwrap();
            Key {
                files: vec![FileStamp::read(&path).unwrap()],
                device: "cpu".into(),
                model: "turbo".into(),
                language: "ja".into(),
                gpu_uuid: None,
                audio_preprocess: "none".into(),
                keep_fillers: true,
            }
        }
        fn command(&self) -> Command {
            let mut cmd = Command::new(env::current_exe().unwrap());
            cmd.args([
                "--exact",
                "speech_preparation::tests::fake_engine_child",
                "--nocapture",
            ])
            .env("LOTT_PREPARATION_TEST_CHILD", &self.dir);
            cmd
        }
        fn await_ready(&self) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !self.dir.join("ready").exists() {
                assert!(Instant::now() < deadline, "fake child failed to initialize");
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn fake_engine_child() {
        let Some(dir) = env::var_os("LOTT_PREPARATION_TEST_CHILD").map(PathBuf::from) else {
            return;
        };
        fs::write(dir.join("ready"), b"initialized").unwrap();
        let mut input = Vec::new();
        std::io::stdin().read_to_end(&mut input).unwrap();
        fs::write(dir.join("received"), &input).unwrap();
    }

    #[test]
    fn child_receives_nothing_until_explicit_audio_and_eof() {
        let fixture = Fixture::new();
        let mut process = EngineProcess::spawn(fixture.command(), None, true).unwrap();
        fixture.await_ready();
        assert!(!fixture.dir.join("received").exists());
        assert!(process.child.lock().unwrap().try_wait().unwrap().is_none());
        let mut stdin = process.child.lock().unwrap().stdin.take().unwrap();
        stdin.write_all(b"synthetic WAV bytes").unwrap();
        drop(stdin);
        assert!(process.finish(|_| {}).unwrap().status.success());
        assert_eq!(
            fs::read(fixture.dir.join("received")).unwrap(),
            b"synthetic WAV bytes"
        );
    }

    #[test]
    fn cancellation_kills_owned_child_and_reaps_it_without_sending_audio() {
        let fixture = Fixture::new();
        let job = Job::new(fixture.key());
        let mut process = EngineProcess::spawn(fixture.command(), Some(&job), true).unwrap();
        fixture.await_ready();
        job.cancel();
        assert!(!process.finish(|_| {}).unwrap().status.success());
        assert!(process.child.lock().unwrap().try_wait().unwrap().is_some());
        assert!(!fixture.dir.join("received").exists());
    }

    #[test]
    fn replacement_and_settings_invalidate_preparation() {
        let fixture = Fixture::new();
        let key = fixture.key();
        assert!(key.is_current());
        for replacement in ["language", "device", "gpu", "filter", "model"] {
            let mut changed = key.clone();
            match replacement {
                "language" => changed.language = "en".into(),
                "device" => changed.device = "cuda".into(),
                "gpu" => changed.gpu_uuid = Some("another GPU".into()),
                "filter" => changed.audio_preprocess = "low_noise".into(),
                _ => changed.model = "large-v3".into(),
            }
            assert_ne!(key, changed);
        }
        fs::write(&key.files[0].path, b"replacement with different size").unwrap();
        assert!(!key.is_current());
    }

    #[test]
    fn idle_job_expires_and_failed_preparation_can_be_claimed_without_waiting() {
        let fixture = Fixture::new();
        let job = Job::new(fixture.key());
        job.publish(None, Duration::from_millis(1));
        assert!(job.cancelled.load(Ordering::SeqCst));
        assert!(job.claim().unwrap().is_none());
        let failed = Job::new(fixture.key());
        failed.state.lock().unwrap().claimed = true;
        failed.publish(None, Duration::from_secs(120));
        assert!(failed.claim().unwrap().is_none());
    }

    #[test]
    fn expiry_reaps_waiting_process_and_removes_private_wav() {
        let fixture = Fixture::new();
        let key = fixture.key();
        let job = Job::new(key.clone());
        let process = EngineProcess::spawn(fixture.command(), Some(&job), true).unwrap();
        fixture.await_ready();
        let child = Arc::clone(&process.child);
        let wav = fixture.dir.join("decoded.wav");
        write_private_temp_file(&wav, b"synthetic decoded bytes").unwrap();
        let mut files = TempFileGuard::new();
        files.push(wav.clone());
        let prepared = Prepared {
            key,
            process,
            wav: wav.clone(),
            temp_dir: fixture.dir.clone(),
            model: PathBuf::new(),
            engine: PathBuf::new(),
            out_json: fixture.dir.join("result.json"),
            gpu: None,
            _files: files,
        };
        job.publish(Some(prepared), Duration::from_millis(1));
        assert!(child.lock().unwrap().try_wait().unwrap().is_some());
        assert!(!wav.exists());
        assert!(!fixture.dir.join("received").exists());
    }

    #[test]
    fn taking_mismatched_settings_cancels_the_cached_process() {
        let _cache = CACHE_TEST_LOCK.lock().unwrap();
        let fixture = Fixture::new();
        let key = fixture.key();
        let job = Job::new(key.clone());
        let mut process = EngineProcess::spawn(fixture.command(), Some(&job), true).unwrap();
        fixture.await_ready();
        *PENDING.lock().unwrap() = Some(Arc::clone(&job));
        let mut different = key;
        different.audio_preprocess = "volume_boost".into();
        assert!(take(&different).unwrap().is_none());
        assert!(job.cancelled.load(Ordering::SeqCst));
        assert!(!process.finish(|_| {}).unwrap().status.success());
        assert!(!fixture.dir.join("received").exists());
    }

    #[test]
    fn matching_cache_reuses_child_and_removes_wav_after_explicit_start() {
        let _cache = CACHE_TEST_LOCK.lock().unwrap();
        let fixture = Fixture::new();
        let key = fixture.key();
        let job = Job::new(key.clone());
        let process = EngineProcess::spawn(fixture.command(), Some(&job), true).unwrap();
        fixture.await_ready();
        let pid = process.child.lock().unwrap().id();
        let wav = fixture.dir.join("decoded.wav");
        write_private_temp_file(&wav, b"synthetic decoded bytes").unwrap();
        let mut files = TempFileGuard::new();
        files.push(wav.clone());
        let prepared = Prepared {
            key: key.clone(),
            process,
            wav: wav.clone(),
            temp_dir: fixture.dir.clone(),
            model: PathBuf::new(),
            engine: PathBuf::new(),
            out_json: fixture.dir.join("result.json"),
            gpu: None,
            _files: files,
        };
        *PENDING.lock().unwrap() = Some(Arc::clone(&job));
        let publisher = thread::spawn(move || job.publish(Some(prepared), IDLE_TIMEOUT));
        let mut reused = take(&key).unwrap().expect("prepared process reused");
        publisher.join().unwrap();
        assert_eq!(reused.process.child.lock().unwrap().id(), pid);
        assert!(!fixture.dir.join("received").exists());
        assert!(reused.run(|_| {}).unwrap().status.success());
        assert_eq!(fs::read(fixture.dir.join("received")).unwrap(), b"start\n");
        drop(reused);
        assert!(!wav.exists());
    }
}

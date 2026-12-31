# Local Transcription for Therapy (LoTT) v0.9.10

臨床心理・カウンセリング会話の文字起こし、話者分離、文章校正を、PC 内で行うデスクトップアプリです。

v0.9.10 では、文字起こしの事前準備を追加し、注意喚起辞書を拡充しました。Windows の日本語ユーザー名で起きる話者分離の不具合を修正し、Windows と Linux の会話データ保護も強化しています。

## ダウンロード

| ファイル | 対象 | 内容 |
| --- | --- | --- |
| `LoTT-v0.9.10-windows-x64-vulkan-setup.exe` | Windows 10 / 11 x64 | Full 版。Vulkan 対応 GPU を利用でき、GPU がなければ CPU で処理します |
| `LoTT-v0.9.10-windows-x64-editor-setup.exe` | Windows 10 / 11 x64・GPU 不要 | Editor 版。文字起こし済み JSON の読込・編集・書き出し向けです |
| `LoTT-v0.9.10-linux-x64-vulkan.AppImage` / `.deb` | Linux x64 | Full 版。Vulkan 対応 GPU を利用でき、GPU がなければ CPU で処理します |
| `LoTT-v0.9.10-linux-x64-editor.AppImage` / `.deb` | Linux x64 | Editor 版。文字起こし済み JSON の読込・編集・書き出し向けです |
| `SHA256SUMS.txt` | 共通 | 配布ファイルの SHA-256 チェックサムです |

Linux 版は Ubuntu 24.04 の Docker 環境でビルドできます。このリリース向けにビルド済みの AppImage と deb も用意しています。自分でビルドする場合は、リポジトリ直下で Full 版は `bash scripts/build-appimage-docker.sh`、Editor 版は `bash scripts/build-appimage-docker.sh --editor` を実行してください。[Linux 版のビルド手順](https://github.com/Hironori-Abe/local-transcription-for-therapy/blob/v0.9.10/docs/release-build-linux.md)

## v0.9.9 からの変更

### 文字起こし・編集

- Full 版は音声ファイルを選ぶと、音声変換と Whisper の初期化をバックグラウンドで進めます。準備結果を再利用して、開始ボタンを押してからの待ち時間を短縮します。文字起こし自体は開始ボタンを押してから実行します。
- 氏名・地名などの注意喚起辞書を拡充しました。敬称の付いていないカタカナの人名も検出しやすくなりました。
- Windows のユーザー名などに日本語が含まれると、話者分離が完了しても結果を読み込めないことがあった問題を修正しました。

### プライバシーとセキュリティ

- Windows では、アプリ本体が異常終了したときに作業用メモリがエラー報告に含まれないよう、設定を強化しました。Linux では本体のコアダンプを禁止し、音声処理や画面表示を担う子プロセスにも、メモリ領域をダンプから除く設定を適用します。これらの設定で保護できる範囲は、OS の診断機能や管理者の設定によって異なります。[クラッシュダンプ対策の範囲](https://github.com/Hironori-Abe/local-transcription-for-therapy/blob/v0.9.10/docs/crash-dump-protection.md)
- Windows の画面表示に使う WebView2 に、外向き通信を抑える設定を適用しました。右クリックメニューはコピー・貼り付けなどの基本編集操作に絞りました。編集画面のマイクボタンでは、PC 内の Whisper を利用できます。厳密な通信遮断には OS やファイアウォールの設定が必要です。[オフライン動作の確認手順](https://github.com/Hironori-Abe/local-transcription-for-therapy/blob/v0.9.10/docs/offline-verification.md)
- 音声処理プログラムによるプロキシ経由の通信を抑え、モデルは PC 内の通常ファイルに限定しました。モデルのダウンロードは HTTPS に限定し、処理に失敗したときの画面には音声処理プログラムの生の診断出力を表示しません。
- Angular 22、Tauri 2.11、ZIP ライブラリの更新を取り込みました。Linux の Rust `glib` には上流のセキュリティ修正を適用し、AppImage には修正済みの Brotli デコーダを同梱するようビルド手順を更新しました。

### Linux の表示と配布

- AppImage のビルドは、GTK の起動スクリプトが X11 を強制する場合に、Wayland / X11 と日本語入力の設定を補正します。X11 の強制がない新しい起動スクリプトも使えます。
- AppImage の起動用ラッパーの実行権限を修正しました。Editor 版の実行ファイル名とアイコン名を分け、Full 版と Editor 版の deb を同じ環境にインストールできるようにしました。
- WSL2 Ubuntu で Full 版・Editor 版の AppImage と deb を検証しました。Full 版では CPU での文字起こし・話者分離と JSON の保存・再読込、Editor 版ではデモ JSON と音声の読込、再生・一時停止、編集と保存を確認しました。Linux 実機での GPU 処理と、各ディストリビューションでの動作は未検証です。
- WSL2 などの最小構成で日本語が四角い記号に見える場合は、ホストの Linux 環境に日本語フォントを導入してください。WSL2 Ubuntu では `fonts-noto-cjk` の導入後に日本語の表示を確認しました。

## 更新と動作要件

- v0.9.9 から更新する場合は、お使いの版に対応するインストーラーを選んでください。すでにセットアップ済みの音声モデルは引き続き利用できます。
- Full 版で GPU を使う場合は Vulkan 対応ドライバーと VRAM 6 GB 以上を推奨します。CPU で処理する場合は RAM 16 GB 以上、AVX2 対応 CPU、8 論理スレッド以上が必要です。初回セットアップではモデル用に約 1.7 GB の空き容量を用意してください。
- Editor 版の JSON 編集にモデルは不要です。マイク音声入力を利用する場合は、設定タブから音声入力パック（約 1.6 GB）を取得してください。
- 初回のモデル取得にはインターネット接続が必要です。取得後は文字起こし・話者分離・校正をオフラインで使えます。

> Windows インストーラーはコード署名されていないため、初回実行時に SmartScreen の警告が表示されることがあります。配布元と SHA-256 を確認してから実行してください。

## ライセンス

- 本体は Apache-2.0 です。同梱の `LICENSE` と `NOTICE` を参照してください。
- 音声エンジン、モデル、その他の依存ライブラリについては、同梱の `THIRD_PARTY_LICENSES.md` と `licenses/` を参照してください。

> **CPU版について:** CPU版は動作確認・試用向けです。頻繁または継続的に利用する場合は、対応するGPU版の利用を推奨します。ダウンロードするファイル名と対象環境をご確認ください。

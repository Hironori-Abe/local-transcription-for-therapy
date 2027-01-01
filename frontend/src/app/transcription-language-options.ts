export interface TranscriptionLanguageOption {
  value: string;
  label: string;
  diarizationSupported: boolean;
}

/**
 * Languages for the Whisper microphone workflow and labels for older settings. A false
 * `diarizationSupported` value marks language coverage that LoTT has not
 * verified; it only affects the option label and never gates diarization.
 */
const WHISPER_LANGUAGE_CATALOG: ReadonlyArray<TranscriptionLanguageOption> = [
  { value: 'ja', label: '日本語', diarizationSupported: true },
  { value: 'en', label: '英語', diarizationSupported: true },
  { value: 'zh', label: '中国語', diarizationSupported: true },
  { value: 'hi', label: 'ヒンディー語', diarizationSupported: true },
  { value: 'te', label: 'テルグ語', diarizationSupported: true },
  { value: 'bn', label: 'ベンガル語', diarizationSupported: true },
  { value: 'kn', label: 'カンナダ語', diarizationSupported: true },
  { value: 'ko', label: '韓国語（話者分離非対応）', diarizationSupported: false },
  { value: 'ar', label: 'アラビア語（話者分離非対応）', diarizationSupported: false },
  { value: 'de', label: 'ドイツ語（話者分離非対応）', diarizationSupported: false },
  { value: 'es', label: 'スペイン語（話者分離非対応）', diarizationSupported: false },
  { value: 'fr', label: 'フランス語（話者分離非対応）', diarizationSupported: false },
  { value: 'it', label: 'イタリア語（話者分離非対応）', diarizationSupported: false },
  { value: 'pt', label: 'ポルトガル語（話者分離非対応）', diarizationSupported: false },
  { value: 'ru', label: 'ロシア語（話者分離非対応）', diarizationSupported: false },
  { value: 'fa', label: 'ペルシア語（話者分離非対応）', diarizationSupported: false },
  { value: 'id', label: 'インドネシア語（話者分離非対応）', diarizationSupported: false },
  { value: 'tr', label: 'トルコ語（話者分離非対応）', diarizationSupported: false },
  { value: 'vi', label: 'ベトナム語（話者分離非対応）', diarizationSupported: false },
  { value: 'th', label: 'タイ語（話者分離非対応）', diarizationSupported: false },
  { value: 'ur', label: 'ウルドゥー語（話者分離非対応）', diarizationSupported: false },
  { value: 'ta', label: 'タミル語（話者分離非対応）', diarizationSupported: false },
  { value: 'mr', label: 'マラーティー語（話者分離非対応）', diarizationSupported: false },
  { value: 'sw', label: 'スワヒリ語（話者分離非対応）', diarizationSupported: false }
];

const COHERE_LANGUAGE_CODES = new Set(['ar', 'de', 'el', 'en', 'es', 'fr', 'it', 'ja', 'ko', 'nl', 'pl', 'pt', 'vi', 'zh']);

export const TRANSCRIPTION_LANGUAGE_OPTIONS: ReadonlyArray<TranscriptionLanguageOption> = [
  ...WHISPER_LANGUAGE_CATALOG.filter(({ value }) => COHERE_LANGUAGE_CODES.has(value))
    .map((option) => option.value === 'zh' ? { ...option, label: '中国語（普通話）' } : option),
  { value: 'el', label: 'ギリシャ語（話者分離非対応）', diarizationSupported: false },
  { value: 'nl', label: 'オランダ語（話者分離非対応）', diarizationSupported: false },
  { value: 'pl', label: 'ポーランド語（話者分離非対応）', diarizationSupported: false }
];

export const VOICE_INPUT_LANGUAGE_OPTIONS = WHISPER_LANGUAGE_CATALOG.map(({ value, label }) => ({
  value, label: label.replace('（話者分離非対応）', '')
}));

export function isSupportedTranscriptionLanguage(code: string): boolean {
  return COHERE_LANGUAGE_CODES.has(code);
}

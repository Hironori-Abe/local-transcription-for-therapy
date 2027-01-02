export interface TranscriptionLanguageOption {
  value: string;
  label: string;
}

export const TRANSCRIPTION_LANGUAGE_OPTIONS: ReadonlyArray<TranscriptionLanguageOption> = [
  { value: 'ja', label: '日本語' },
  { value: 'auto', label: '自動選択' },
  { value: 'en', label: '英語' },
  { value: 'zh', label: '中国語（普通話）' },
  { value: 'ko', label: '韓国語' },
  { value: 'ar', label: 'アラビア語' },
  { value: 'de', label: 'ドイツ語' },
  { value: 'es', label: 'スペイン語' },
  { value: 'fr', label: 'フランス語' },
  { value: 'it', label: 'イタリア語' },
  { value: 'pt', label: 'ポルトガル語' },
  { value: 'vi', label: 'ベトナム語' },
  { value: 'el', label: 'ギリシャ語' },
  { value: 'nl', label: 'オランダ語' },
  { value: 'pl', label: 'ポーランド語' }
];

const COHERE_LANGUAGE_CODES = new Set(TRANSCRIPTION_LANGUAGE_OPTIONS.map(({ value }) => value));

export const VOICE_INPUT_LANGUAGE_OPTIONS = TRANSCRIPTION_LANGUAGE_OPTIONS;

export function isSupportedTranscriptionLanguage(code: string): boolean {
  return COHERE_LANGUAGE_CODES.has(code);
}

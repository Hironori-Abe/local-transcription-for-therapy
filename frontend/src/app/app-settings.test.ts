import assert from 'node:assert/strict';
import test from 'node:test';

import type {
  AppSettingsV1
} from './app-settings.ts';
import {
  resolveGeneralAppSettingsValue
} from './app-utils.ts';
import {
  isSupportedTranscriptionLanguage,
  TRANSCRIPTION_LANGUAGE_OPTIONS,
  VOICE_INPUT_LANGUAGE_OPTIONS
} from './transcription-language-options.ts';

const options = {
  playbackRateOptions: [0.75, 1, 1.25]
};

test('general app settings normalize every supported persisted section', () => {
  const settings: AppSettingsV1 = {
    transcription: { device: 'CPU', language: 'EN' },
    playback: { rate: 1.25 },
    proofread: {
      chunkSize: 99,
      chunkMaxChars: 100,
      locationDetectionScope: { mode: 'selectedRegions', area: 'kanto', prefectures: ['13'] }
    },
    diarization: { device: 'cuda', speakerCount: 9.8 },
    export: { addUtteranceNumber: true }
  };

  assert.deepEqual(resolveGeneralAppSettingsValue(settings, options), {
    transcriptionDevice: 'cpu',
    transcriptionLanguage: 'en',
    playbackRate: 1.25,
    proofread: {
      chunkSize: 64,
      chunkMaxChars: 200,
      locationDetectionScope: {
        mode: 'selectedRegions',
        area: 'kanto',
        prefectures: ['13'],
        prefecturesByArea: { kanto: ['13'] }
      }
    },
    diarizationDevice: 'cuda',
    speakerCount: 5,
    addUtteranceNumber: true
  });
});

test('general app settings omit invalid optional values without replacing current UI state', () => {
  const settings = {
    playback: { rate: 3 },
    diarization: { speakerCount: Number.NaN },
    export: { addUtteranceNumber: 'yes' }
  } as unknown as AppSettingsV1;

  assert.deepEqual(resolveGeneralAppSettingsValue(settings, options), {});
});

test('general app settings preserve unrecognized language and proofread defaults', () => {
  const settings: AppSettingsV1 = {
    transcription: { device: 'cuda', language: 'unknown' },
    proofread: {},
    diarization: { device: 'cuda', speakerCount: -4 }
  };

  assert.deepEqual(resolveGeneralAppSettingsValue(settings, options), {
    transcriptionDevice: 'cuda',
    transcriptionLanguage: 'unknown',
    proofread: {
      locationDetectionScope: {
        mode: 'commonOnly',
        area: 'kanto',
        prefectures: [],
        prefecturesByArea: {}
      }
    },
    diarizationDevice: 'cuda',
    speakerCount: 1
  });
});

test('Cohere exposes its published languages and old settings keep their codes', () => {
  assert.deepEqual(
    TRANSCRIPTION_LANGUAGE_OPTIONS.map(({ value }) => value).sort(),
    ['ar', 'de', 'el', 'en', 'es', 'fr', 'it', 'ja', 'ko', 'nl', 'pl', 'pt', 'vi', 'zh']
  );
  assert.equal(VOICE_INPUT_LANGUAGE_OPTIONS.length, 24);
  assert.ok(TRANSCRIPTION_LANGUAGE_OPTIONS.slice(0, 3).every(({ diarizationSupported }) => diarizationSupported));
  assert.ok(TRANSCRIPTION_LANGUAGE_OPTIONS.slice(3).every(({ diarizationSupported, label }) =>
    !diarizationSupported && label.endsWith('（話者分離非対応）')
  ));

  const unsupported = VOICE_INPUT_LANGUAGE_OPTIONS.filter(({ value }) => !isSupportedTranscriptionLanguage(value));
  assert.equal(unsupported.length, 13);
  for (const language of [...TRANSCRIPTION_LANGUAGE_OPTIONS, ...unsupported]) {
    assert.equal(
      resolveGeneralAppSettingsValue({ transcription: { language: ` ${language.value.toUpperCase()} ` } }, options)
        .transcriptionLanguage,
      language.value
    );
  }
});

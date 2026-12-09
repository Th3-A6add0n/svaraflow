import { describe, expect, it } from 'vitest';

import { MockBridge } from '../../app/ui/src/bridge';
import type { PresetBundle } from '../../app/ui/src/types';

const silence: PresetBundle<{
  removeLongerThanMs: number;
  keepTalksLongerThanMs: number;
  marginBeforeMs: number;
  marginAfterMs: number;
}> = {
  kind: 'silence',
  schemaVersion: 1,
  defaultId: 'mine',
  presets: [
    {
      id: 'mine',
      name: 'Mine',
      builtin: false,
      schemaVersion: 1,
      value: {
        removeLongerThanMs: 250,
        keepTalksLongerThanMs: 100,
        marginBeforeMs: 60,
        marginAfterMs: 80,
      },
    },
  ],
};

describe('Preset command layer', () => {
  it('loads an empty user bundle, saves and reloads it', async () => {
    const bridge = new MockBridge({ instant: true });
    const empty = await bridge.presetUserLoad('silence');
    expect(empty.presets).toHaveLength(0);
    const saved = await bridge.presetUserSave('silence', silence);
    expect(saved.presets).toHaveLength(1);
    const loaded = await bridge.presetUserLoad('silence');
    expect(loaded.presets[0].value.removeLongerThanMs).toBe(250);
  });

  it('exports and re-imports a bundle and rejects the wrong kind', async () => {
    const bridge = new MockBridge({ instant: true });
    const text = await bridge.presetExport('silence', silence);
    const imported = await bridge.presetImport<(typeof silence)['presets'][number]['value']>(
      'silence',
      text,
    );
    expect(imported.presets[0].id).toBe('mine');
    await expect(bridge.presetImport('captions', text)).rejects.toThrow('preset_invalid');
  });
});

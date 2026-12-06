// @vitest-environment happy-dom
/**
 * What the extensions shelf offers for each kind of extension.
 *
 * The distinction this locks down is built-in versus installed. A built-in's
 * files are inside the app bundle, so Remove cannot mean anything for one — it
 * would either fail or last until the next update. The backend refuses the call
 * regardless; this is the half of the contract the user actually sees, and it
 * is one `Show` away from silently coming back.
 */
import { render, screen, cleanup } from '@solidjs/testing-library';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ExtensionRecord } from '../extensions/extensionStore';

const uninstallExtension = vi.fn(async () => {});

const state: { loaded: boolean; extensions: ExtensionRecord[] } = {
  loaded: true,
  extensions: [],
};

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

vi.mock('../extensions/extensionStore', () => ({
  extensionState: state,
  bindingErrors: () => [],
  installExtension: vi.fn(async () => {}),
  installExtensionFromGit: vi.fn(async () => {}),
  reloadExtension: vi.fn(async () => {}),
  setExtensionEnabled: vi.fn(async () => {}),
  setSettingValue: vi.fn(),
  settingValue: () => '',
  uninstallExtension: (...args: unknown[]) => uninstallExtension(...(args as [])),
}));

const { default: ExtensionsPanel } = await import('./ExtensionsPanel');

function extension(overrides: Partial<ExtensionRecord>): ExtensionRecord {
  return {
    id: 'com.example.thing',
    name: 'Thing',
    version: '1.0.0',
    source: '/somewhere/thing',
    permissions: [],
    enabled: true,
    builtin: false,
    manifest: null,
    referenceProvider: null,
    termProvider: null,
    slideProvider: null,
    readerPanes: [],
    projectViews: [],
    itemDetailLines: null,
    equationConverter: null,
    selectionConverter: false,
    commands: [],
    panels: [],
    selectionActions: [],
    citationActions: [],
    documentTasks: [],
    equationActions: [],
    statementActions: [],
    network: [],
    settings: [],
    keybindings: [],
    iconUrl: null,
    error: null,
    log: [],
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  state.extensions = [];
  vi.clearAllMocks();
});

describe('ExtensionsPanel', () => {
  it('offers Remove for an installed extension', () => {
    state.extensions = [extension({})];
    render(() => <ExtensionsPanel />);
    expect(screen.getByRole('button', { name: 'Remove' })).toBeTruthy();
    expect(screen.queryByText('Built in')).toBeNull();
  });

  it('never offers Remove for a built-in', () => {
    state.extensions = [extension({ id: 'speedyf.references', name: 'References', builtin: true })];
    render(() => <ExtensionsPanel />);
    expect(screen.queryByRole('button', { name: 'Remove' })).toBeNull();
    // Disabling is the equivalent, and it is the control that must stay.
    const toggle = screen.getByRole('switch', { name: 'Enable References' }) as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    expect(screen.getByText('Built in')).toBeTruthy();
  });

  it('marks only the built-in when both kinds are listed', () => {
    state.extensions = [
      extension({ id: 'speedyf.references', name: 'References', builtin: true }),
      extension({}),
    ];
    render(() => <ExtensionsPanel />);
    expect(screen.getAllByText('Built in')).toHaveLength(1);
    expect(screen.getAllByRole('button', { name: 'Remove' })).toHaveLength(1);
  });

  it('tags an extension that uses the internet with its hosts, on or off', () => {
    state.extensions = [
      extension({
        id: 'dev.speedyf.mathlatex',
        name: 'Math to LaTeX',
        builtin: true,
        enabled: false,
        permissions: ['network'],
        network: ['export.arxiv.org', 'api.crossref.org'],
      }),
      extension({}),
    ];
    render(() => <ExtensionsPanel />);
    const tags = screen.getAllByText(/^Uses the internet:/);
    expect(tags).toHaveLength(1);
    expect(tags[0]!.textContent).toBe('Uses the internet: export.arxiv.org, api.crossref.org');
    // Off, and offered to be switched on: enabling is the consent.
    const toggle = screen.getByRole('switch', { name: 'Enable Math to LaTeX' }) as HTMLInputElement;
    expect(toggle.checked).toBe(false);

    cleanup();
    state.extensions = [
      extension({ enabled: true, permissions: ['network'], network: ['export.arxiv.org'] }),
    ];
    render(() => <ExtensionsPanel />);
    expect(screen.getByText('Uses the internet: export.arxiv.org')).toBeTruthy();
  });
});

// @vitest-environment happy-dom
/**
 * Settings is a page of Home, beside Recents, Library and Extensions: a
 * section of the rail, and the page Cmd+, asks Home for (`showHomePanel`).
 * The panels themselves are stood in for: each talks to the engine, and this
 * is about which one Home shows.
 */
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('./RecentsPanel', () => ({ default: () => <h2>Recents page</h2> }));
vi.mock('./LibraryPanel', () => ({ default: () => <h2>Library page</h2> }));
vi.mock('./ExtensionsPanel', () => ({ default: () => <h2>Extensions page</h2> }));
vi.mock('./SettingsPanel', () => ({ default: () => <h2>Settings page</h2> }));
vi.mock('../projects/LaunchToggle', () => ({ default: () => null }));
vi.mock('../document/tabsController', () => ({ openFromDialog: vi.fn() }));

const { default: HomeScreen, showHomePanel } = await import('./HomeScreen');

afterEach(cleanup);

describe('Home: Settings', () => {
  it('is a section of the rail that shows the Settings page in place', () => {
    render(() => <HomeScreen />);
    expect(screen.getByRole('heading', { name: 'Recents page' })).toBeTruthy();
    const item = screen.getByRole('button', { name: 'Settings' });
    fireEvent.click(item);
    expect(screen.getByRole('heading', { name: 'Settings page' })).toBeTruthy();
    expect(item.getAttribute('aria-current')).toBe('page');
  });

  it('opens on the Settings page when asked on the way in', () => {
    showHomePanel('settings');
    render(() => <HomeScreen />);
    expect(screen.getByRole('heading', { name: 'Settings page' })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: 'Recents page' })).toBeNull();
  });
});

// @vitest-environment happy-dom
/** The toggle moves the window between Home and Projects, and leaves the
 * "Launch screen" preference to Settings. */
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/transport/engine', () => ({ engine: {} }));

const { default: LaunchToggle } = await import('./LaunchToggle');
const { settings, updateSettings } = await import('../../stores/settings');
const { screen: shown, showScreen } = await import('../../stores/screenStore');

afterEach(cleanup);

describe('LaunchToggle', () => {
  it('switches the screen without writing launchScreen', () => {
    updateSettings({ launchScreen: 'home' });
    showScreen('home');
    render(() => <LaunchToggle />);
    const home = screen.getByRole('radio', { name: 'Home' });
    const projects = screen.getByRole('radio', { name: 'Projects' });
    expect(home.getAttribute('aria-checked')).toBe('true');

    fireEvent.click(projects);
    expect(shown()).toBe('projects');
    expect(settings.launchScreen).toBe('home');
    expect(projects.getAttribute('aria-checked')).toBe('true');
    expect(home.getAttribute('aria-checked')).toBe('false');

    fireEvent.click(home);
    expect(shown()).toBe('home');
  });
});

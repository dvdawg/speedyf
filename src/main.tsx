/* @refresh reload */
import { render } from 'solid-js/web';
import App from './app/App';
import SettingsWindow from './features/settings/SettingsWindow';
import AudienceWindow from './features/present/AudienceWindow';
import './styles/global.css';
import './styles/design-system.css';
import { markPlatform } from './lib/platform';

markPlatform(document.documentElement);

const root = document.getElementById('root');
if (!root) throw new Error('missing #root element');

// One bundle, three kinds of window: documents, the Settings window, and the
// projector window while presenting.
const kind = new URLSearchParams(window.location.search).get('window');
render(
  () =>
    kind === 'settings' ? <SettingsWindow /> : kind === 'audience' ? <AudienceWindow /> : <App />,
  root
);

// Development only: the markup export self-test (src-tauri/src/markup_selftest.rs).
if (import.meta.env.DEV && kind !== 'settings' && kind !== 'audience') {
  void import('./features/markup/selftest')
    .then((m) => m.installMarkupSelftest())
    .catch(() => undefined);
}

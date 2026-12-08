/** Install Update on the Settings page: the menu item's action (and its
 * title, which follows the job), in the window itself, with a line on what
 * it does or why this copy can't. Progress and output stay in the update
 * panel the button opens. */
import { Show } from 'solid-js';
import { installUpdate, openUpdatePanel, updateState } from './updateStore';
import { menuTitle, settingText } from './updateText';
import './update.css';

export default function UpdateSetting() {
  const supported = () => updateState.status?.supported ?? false;
  const failed = () => updateState.status?.phase.kind === 'failed';
  return (
    <div class="home-setting update-setting">
      <div class="home-setting-text">
        <span class="home-setting-title">Updates</span>
        <span class="home-setting-desc">{settingText(updateState.status)}</span>
      </div>
      <div class="update-setting-actions">
        <Show when={failed()}>
          <button type="button" class="secondary-btn" onClick={() => openUpdatePanel()}>
            Details...
          </button>
        </Show>
        <button
          type="button"
          class="primary-btn"
          disabled={!supported()}
          onClick={() => installUpdate()}
        >
          {menuTitle(updateState.status)}
        </button>
      </div>
    </div>
  );
}

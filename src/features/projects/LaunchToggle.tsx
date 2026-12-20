/** Home | Projects. The one control both screens share.
 *
 * It moves this window between the two and leaves the "Launch screen"
 * setting alone: that preference is changed in Settings only, and decides
 * what a new window starts on (screenStore.ts). */
import { For } from 'solid-js';
import type { LaunchScreen } from '../../stores/settings';
import { screen, showScreen } from '../../stores/screenStore';

const OPTIONS: { id: LaunchScreen; label: string }[] = [
  { id: 'home', label: 'Home' },
  { id: 'projects', label: 'Projects' },
];

export default function LaunchToggle(props: { class?: string }) {
  return (
    <div
      class={`projects-launch-toggle${props.class ? ` ${props.class}` : ''}`}
      role="radiogroup"
      aria-label="Screen"
    >
      <For each={OPTIONS}>
        {(option) => (
          <button
            type="button"
            role="radio"
            aria-checked={screen() === option.id}
            classList={{ 'is-active': screen() === option.id }}
            onClick={() => showScreen(option.id)}
          >
            {option.label}
          </button>
        )}
      </For>
    </div>
  );
}

# Theme tokens and the UI kit for plugin web pages

Plugin web pages (stage, side panel, panel popover, plugin dialogs; see [API 1.1](api-1-1.md)) can look and feel like Mumcord without copying its design. Since Mumcord 0.14.0:

- **Theme tokens:** every page gets Mumcord's design tokens as CSS variables on its root element, and they follow the user's theme live (dark, light, high contrast, custom and server themes, accent, text size). They change nothing on their own.
- **UI kit:** a stylesheet that Mumcord serves itself. A page that links it gets Mumcord's buttons, radio buttons, checkboxes, switches, selects, text fields, dialog chrome, section labels and focus ring for plain HTML.

Both are opt-in in the sense that matters: a page that does not use them looks exactly as before.

![A plugin page that uses only the UI kit, dark theme](../images/screenshots/691-plugin-ui-kit-dark.png)
![The same page in the light theme](../images/screenshots/691-plugin-ui-kit-light.png)

## Using the kit

Link the kit in your page's `<head>`:

```html
<link rel="stylesheet" href="/.mumcord/ui-kit-1.css" />
```

The path starts with `/`, so it is the same for every plugin and every folder below `web/`. The file is part of Mumcord, not of your package: it is never downloaded from the internet, and the page's content policy allows exactly this one place besides your own files.

The kit styles elements directly, with zero specificity (`:where(…)`), so any rule of your own wins:

| What                 | HTML                                                                                                                                  |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| Page text and colour | `body` (Mumcord's surface, text colour, font and size)                                                                                |
| Secondary button     | `<button class="mc-button">`                                                                                                          |
| Primary button       | `<button class="mc-button mc-button--primary">`                                                                                       |
| Danger button        | `<button class="mc-button mc-button--danger">`                                                                                        |
| Radio button         | `<input type="radio">`                                                                                                                |
| Checkbox             | `<input type="checkbox">` (also `indeterminate`)                                                                                      |
| Switch               | `<input type="checkbox" role="switch">`                                                                                               |
| Select               | `<select>`                                                                                                                            |
| Text field           | `<input>` of type `text`, `search`, `email`, `url`, `password`, `number`, `tel`; `<textarea>`                                         |
| Option group         | `<fieldset class="mc-options">` with a `<legend>`                                                                                     |
| Option row           | `<label class="mc-option"><input type="radio"> Text</label>`                                                                          |
| Section label        | `<h3 class="mc-section-label">` (or a `legend`)                                                                                       |
| Dialog chrome        | `.mc-dialog`, `.mc-dialog__header`, `.mc-dialog__title`, `.mc-dialog__actions`; `.mc-dialog-backdrop` or `<dialog class="mc-dialog">` |
| Links                | `<a>`                                                                                                                                 |
| Focus ring           | every element with `:focus-visible`                                                                                                   |

Accessibility comes with it: the focus ring is Mumcord's, high contrast (Windows contrast themes and other forced colours) draws every control with system colours, reduced motion turns the animations off, and sizes are in `rem`, so the user's text size applies. Keep real HTML semantics: a `<label>` for every control, `role="switch"` for on/off settings, `<button>` for actions.

## Example page

A complete page that uses only the kit (it is also the E2E fixture `e2e/fixtures/plugins/test-surface/web/kit.html` and the page in the screenshots above):

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Export</title>
    <link rel="stylesheet" href="/.mumcord/ui-kit-1.css" />
  </head>
  <body>
    <form class="mc-dialog" aria-labelledby="title">
      <div class="mc-dialog__header">
        <h2 id="title" class="mc-dialog__title">Export board</h2>
      </div>
      <fieldset class="mc-options">
        <legend class="mc-section-label">Format</legend>
        <label class="mc-option"><input type="radio" name="format" checked /> PNG</label>
        <label class="mc-option"><input type="radio" name="format" /> SVG</label>
      </fieldset>
      <fieldset class="mc-options">
        <legend class="mc-section-label">Options</legend>
        <label class="mc-option"><input type="checkbox" checked /> Include the grid</label>
        <label class="mc-option">
          <input type="checkbox" role="switch" /> Transparent background
        </label>
      </fieldset>
      <p>
        <label for="scale">Scale</label><br />
        <select id="scale">
          <option>1×</option>
          <option selected>2×</option>
        </select>
      </p>
      <div class="mc-dialog__actions">
        <button type="button" class="mc-button">Cancel</button>
        <button type="button" class="mc-button mc-button--primary">Export</button>
      </div>
    </form>
  </body>
</html>
```

## Theme tokens

Mumcord sets these CSS variables on the page's `<html>` element before your own styles and scripts run, and updates them when the user changes the theme. Use them in your own CSS, with or without the kit:

```css
.toolbar {
  background: var(--mumcord-surface-raised);
  border: 1px solid var(--mumcord-border);
  border-radius: var(--mumcord-radius-md);
  padding: var(--mumcord-space-2);
}
```

The colour names are the same as the token names your WASM core gets from `theme.current()` (FR-6.23), so core and page agree:

| Variable                                   | What                      |
| ------------------------------------------ | ------------------------- |
| `--mumcord-text`                           | main text                 |
| `--mumcord-text-muted`                     | hints and secondary text  |
| `--mumcord-accent`                         | the theme's accent colour |
| `--mumcord-danger`, `-warning`, `-success` | status colours            |
| `--mumcord-surface`                        | page background           |
| `--mumcord-surface-raised`                 | cards, fields, dialogs    |
| `--mumcord-border`                         | hairlines                 |

Added for web pages:

| Variable                                                                                           | What                                                                  |
| -------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `--mumcord-text-secondary`, `--mumcord-accent-text`, `--mumcord-on-accent`                         | text between main and muted; accent-coloured text; text on the accent |
| `--mumcord-surface-hover`, `--mumcord-border-strong`                                               | hover background; control borders                                     |
| `--mumcord-focus`, `--mumcord-focus-ring-width`                                                    | focus ring colour and width                                           |
| `--mumcord-primary-bg`, `--mumcord-primary-text`                                                   | the primary button                                                    |
| `--mumcord-backdrop`                                                                               | the dim layer behind dialogs                                          |
| `--mumcord-shadow-raised`, `--mumcord-shadow-primary-glow`, `--mumcord-shadow-primary-glow-hover`  | shadows                                                               |
| `--mumcord-radius-sm`, `-md`, `-lg`, `-full`                                                       | corner radii                                                          |
| `--mumcord-font-family`, `--mumcord-font-family-mono`                                              | fonts                                                                 |
| `--mumcord-font-size-xs` … `-xl`, `--mumcord-font-weight-normal`, `-bold`, `--mumcord-line-height` | type scale                                                            |
| `--mumcord-space-1` … `--mumcord-space-6`                                                          | spacing (0.25 rem to 2 rem)                                           |
| `--mumcord-duration-fast`, `-normal`, `--mumcord-ease-out`                                         | motion (0 ms when the user asks for reduced motion)                   |
| `--mumcord-color-scheme`                                                                           | `dark` or `light`, for `color-scheme`                                 |
| `--mumcord-root-font-size`                                                                         | Mumcord's root font size, for `rem` that matches the app              |

Mumcord's own fonts are not available in plugin pages; `--mumcord-font-family` falls back to the system font, like Mumcord does for scripts its fonts do not cover.

### The mode and theme changes

`<html data-mumcord-theme="…">` holds the mode: `dark`, `light` or `high-contrast` (the system forces its colours; the kit already handles it). On every change Mumcord also fires `mumcordthemechange` on `window`, for pages that draw with a canvas:

```js
addEventListener("mumcordthemechange", (event) => {
  redraw(event.detail.mode); // "dark", "light" or "high-contrast"
});
```

Theme changes never reload the page, and you do not need to forward the theme from your WASM core over the message bridge any more.

Mumcord sets the variables as an inline style on `<html>`, so do not put a `style` attribute on your page's `<html>` element (it would be ignored); style the root from your stylesheet instead.

## Versions

The kit and the token names are part of plugin API 1.x. Within 1.x they only grow: new tokens, new classes and new controls may come, but nothing is renamed or removed, and a control keeps its HTML. The file name carries the major version: a kit that would break pages becomes `ui-kit-2.css`, and `ui-kit-1.css` stays.

Mumcord 0.13.x and older have neither the tokens nor the kit. If your plugin also supports them, give your page fallbacks (`var(--mumcord-accent, #a78bff)`); the kit link simply loads nothing there.

## For Mumcord developers

The kit is not written by hand: `scripts/gen-plugin-ui-kit.mjs` takes the rules from Mumcord's own stylesheets (`ui/src/theme/global.css`, `ui/src/theme/controls.css`, `ui/src/app/shell.css`, `ui/src/features/settings/settings.css`, `ui/src/components/select.css`), swaps the app's class names for the kit's and the app's variables for the page tokens, and writes `crates/plugins/assets/ui-kit-1.css`. A UI test fails when a source stylesheet changed without regenerating the kit, and the script fails when a rule it takes is renamed or gone, so the kit cannot drift from the app. The token list is `ui/src/features/plugins/webview/pageTokens.json`; add tokens there, never rename them.

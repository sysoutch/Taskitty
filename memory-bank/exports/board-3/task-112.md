# Task: Theme-matched shell header text + Header text setting (id=112)

> Exported from Taskitty at `2026-09-14T17:08:35.565Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-09T14:32:10.862Z
- **Start:** 2026-09-09T10:00:00Z
- **Due:** 2026-09-10T18:00:00Z
- **Tags:** UI review, Improvement
- **Members:** @Rainer

## Description

User feedback after card 111 (readable shell headers): header text still reads as generic black/white per theme. Request: when the theme is Taskitty Purple, board/view titles should use a purple font (theme-matched), and the choice must be adjustable in Settings -> Appearance.`n`nPlan:`n- SCSS defaults: give each saturated light shell a deep shade of its own hue for --shell-text/--shell-soft (purple #2e1065, orange #7c2d12, green #14532d); yellow/cyan family keeps dark-warm; dark themes + paper unchanged.`n- app.rs: mirror the per-theme accent override pattern for header text - HEADER_TEXT_PRESETS, theme_default_header_text(), set/clear/apply helpers writing inline --shell-text (+ derived --shell-soft via color-mix) on <html>, localStorage map taskitty.header-text, new Effect, and a Header text section in Settings -> Appearance (presets + Default + custom color input).`n- Rebuild css + wasm, verify live at 127.0.0.1:3000 across themes incl. the settings picker.

## Comments (1)

> **Rainer** — 2026-09-09T14:51:32.288Z
> Outcome: shell-hosted headers now use each theme's own hue instead of generic black/white, and the choice is adjustable in Settings -> Appearance. Taskitty Purple gets a deep-violet title (#2e1065) + 78% violet subtitle on its #a273f7 shell; orange/green shells get burnt-orange-brown / forest-green titles; yellow+cyan family keep dark-warm; dark themes and paper unchanged. New 'Header text' section (below Accent color): 6 presets, Default (theme built-in), custom color input; per-theme memory via localStorage taskitty.header-text, applied as inline --shell-text on <html> with --shell-soft derived at 78% opacity. Also fixed a latent bug this exposed: the existing per-theme accent override never re-skinned anything inside .app for the same reason (see gotcha).`n`nRelevant files: frontend/style/scss/base/_foundation.scss (per-theme --shell-text/--shell-soft defaults; all theme token blocks now :root-only with a NOTE explaining why), frontend/src/app.rs (HEADER_TEXT_PRESETS, theme_default_header_text/effective_header_text/set/clear/apply/load_header_text_overrides, header_text_overrides signal + persisting Effect, settings section markup).`n`nVerification: cargo check -p taskitty-frontend --target wasm32-unknown-unknown EXIT=0; npm run css + dist-css clean (dist re-synced AFTER trunk build — trunk wipes dist/style); live at 127.0.0.1:3000 with exact computed colors: purple rgb(46,16,101), orange rgb(124,45,18), green rgb(20,83,45), taskitty rgb(45,38,9), midnight rgb(244,245,247); Header text picker verified end to end (White preset -> white title live; reload with no interaction -> still white; Default -> back to violet; custom #ff2d95 applied; per-theme memory across theme switches); accent override now resolves inside .app (#8470ff) and survives reload; 0 console errors.`n`nGotcha: inline custom properties on <html> are shadowed by any re-declaration of the same token on a descendant (e.g. .app[data-theme=x]) because an element's own declaration beats inherited values — theme token blocks in _foundation.scss must stay :root-only or both override pickers silently stop working.


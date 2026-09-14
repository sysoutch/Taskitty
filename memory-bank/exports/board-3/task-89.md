# Task: ctrl+v to add image from clipboard to edit task for attachment/cover (id=89)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** done
- **List:** Done (id=12)
- **Added:** 2026-09-07T16:05:39.248Z

## Description

also when adding task and the text field for task name has focus and we do ctrl+v when image is in clipboard, show the image above as preview and on enter add task with that image

## Comments (2)

> **Rainer** — 2026-09-09T19:01:41.924Z
> User report: pasting an image into a quick-add input shows the preview but makes adding a task unusable, and the preview is very big. Root cause found: `.draft-image-preview` had no CSS at all, so the img rendered at natural size (a full screenshot) and blew up the column footer, pushing the add-card input out of reach. Fix in flight: SCSS caps the preview as a 72px cover strip on its own row above the input (`flex-wrap` on `.add-task`, absolutely positioned remove chip), mirrored into runtime-overrides.css per the card-108 sync gotcha. Will verify live via CDP.

> **Rainer** — 2026-09-09T22:47:38.744Z
> Verified end-to-end via CDP: pasting an image into quick-add stages a .draft-image-preview row above the input (full-width, 72px cover thumb with remove button); large pastes are capped and the input stays focused/usable below the preview; card is created with the attachment ('Card added with image'). Also fixed a related overflow found while verifying: columns with exactly 4 cards overflowed BELOW the viewport on tall windows (list-needs-scroll only caps total>4, candidate cap only at <=850px window height), clipping the quick-add input — .list now has max-height:100% (_kanban.scss + runtime-overrides.css) so overflowing columns are capped and .cards scrolls internally. Build gotcha: release binaries embed frontend/dist at compile time, so CSS changes need npm run css && dist-css && cargo build --release -p taskitty plus an app restart.


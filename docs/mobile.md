# Mobile view (air/OS Mobile)

When air/OS Mobile (`MobileShell`) is running, or a 2-in-1 is folded into a tablet with the
shell enabled, VectorCraft's main window fills the screen and switches to a touch layout built
after Mobile Kit's metal look (the early iPhone and iPad). It is laid out like Affinity Designer
or Vectornator on an iPad: a full-bleed canvas, a tool rail, and the inspector panels as sheets
on a phone or a side column on a tablet. The desktop layout (its bars, toolbar, docked and
floating panels, rulers and scroll bars) is left as it was: leaving the mobile view brings it
back unchanged.

The other Craft apps on air/OS use the same scheme (host event, action sheet, toasts, metal
bars, bottom segments, sheets and side column), so they behave alike.

## Phone and tablet

The window's width decides, as in the other air/OS mobile views: narrower than 18 touch
targets (810 px at the default 12 pt font, so a 720 px phone) is a phone, wider is a tablet.

| | Phone | Tablet |
| --- | --- | --- |
| Top bar | **Documents** (back), the document's name (• when unsaved), Undo, Redo, ⋯ | the same, with buttons for the four pages |
| Tools | a bottom bar: one button per tool group (Selection, Pen, Shapes, Type, Paint, …) showing its current tool; tapping the lit one opens the group's tools in a sheet | a rail on the left with every group; tapping a lit group with more tools opens them in a flyout beside the rail |
| Pages | **Layers**, **Properties**, **Appearance** (fill, stroke, transparency), **Color** (the colour picker and swatches) on the bottom bar, each opening a bottom sheet with **Done** and a segmented switch | the same pages in a column on the right, opened from the top bar |

- **Canvas.** The whole space between the bars, without rulers or scroll bars. A finger on it
  works the current tool as a mouse would: it selects and drags objects and their handles,
  draws shapes, pencil and brush strokes and pen paths, in any direction (see *Drawing with a
  finger*). With the **Hand**, **Zoom** or **Rotate View** tool a finger slide scrolls the canvas
  instead (the shell's touch scrolling, which follows the finger exactly). The floating − / fit
  / + buttons in the corner zoom out, fit the artboard and zoom in.
- **⋯** opens Mobile Kit's native action sheet: New Document, Open, Save, Save As, Export as
  PNG / SVG / PDF, Print, Document Setup, Fit Artboard in Window, Fit All in Window, Actual Size,
  Settings, and Close Document (red). Save confirms with a toast.
- **Documents** is the start screen: the open documents as cards (tap one to go back to it), New
  (Custom and the document presets: Letter, A4, Web 1920 × 1080, Phone, Postcard, Social square),
  and the recent files with Open. File panels are the native ones.

## Drawing with a finger

VectorCraft asks MobileShell for direct touch (Mobile Kit 4) on the canvas: while a tool other
than Hand, Zoom and Rotate View is chosen, a finger that comes down on the canvas is a mouse
there (the press where it lands, the moves, the release where it lifts), and a long press
neither selects text nor brings up the shell's Edit menu. The bars, the tool rail and the pages
keep finger scrolling. A dialog or a pop-up open over the canvas (one that covers at least
three touch targets of it both ways) switches direct touch off while it is up, so a finger
scrolls its lists; the contextual task bar and other strips over the canvas take taps and drags
either way.

The window is one GPU view, so `crates/ui-egui/src/mobile.rs` keeps the canvas rectangle of the
last pass (`Mobile::direct_rect`) and `apps/vectorcraft-haiku/src/shell.rs` hands it to
`vc_host_direct_touch` → `BMobileKit::SetDirectTouch(view, rect)` in logical pixels, only when it
changed (the bars, sheets and side column move it). A shell without direct touch (MobileShell
before Mobile Kit 4) ignores it: there a finger slide scrolls the canvas, and drawing needs a pen
or a mouse.

## How it is built

- `apps/vectorcraft-haiku/native/host.cpp`: the `MOBV` resource
  (`resources/VectorCraft.rdef`) lists the app in the shell; `BMobileKit::PrepareWindow` on the
  main window; on `B_MOBILE_VIEW_CHANGED` (which can repeat) the window hides its native menu
  bar, lifts its size limits (the desktop's come back when it leaves) and pushes
  `VC_MOBILE_VIEW` (`x` 1 or 0). `vc_host_touch_target`, `vc_host_mobile_skin`
  (`CurrentSkin()`), `vc_host_action_sheet` (its answer comes back as `VC_SHEET_ANSWER` with the
  item or -1), `vc_host_toast` and `vc_host_direct_touch`. Mobile Kit's header is vendored in `native/mobile-kit/` (see
  its `UPSTREAM.md`).
- `apps/vectorcraft-haiku/src/shell.rs` hands the event, the touch target and the skin to the
  interface, and shows its action sheets and toasts.
- `crates/ui-egui/src/mobile.rs` is the touch layout; `crates/ui-egui/src/mobile/metal.rs` draws
  the metal bars, buttons, segmented controls, sheets and grouped tables (shared with the other
  Crafts). Upstream's files change only where they are hooked in (`lib.rs` and `app.rs`), so
  merges from upstream stay easy.

## Limits

- MobileShell has no multi-touch, so there is no pinch: zoom with the corner buttons, the Zoom
  tool or ⋯.
- With a drawing tool chosen, scrolling the canvas means the Hand tool or the zoom buttons
  (no two-finger pan on a touch screen).
- Under a shell without direct touch a finger's drag scrolls, so drawing and dragging objects
  need a pen or a mouse there.
- The pages are the desktop's panels with touch spacing; some of their small controls (swatch
  cells, the layer row icons) keep the desktop's size.

## Testing direct touch

Tested in the mobile-view VM under MobileShell built from the Haiku branch
`mobile-direct-touch`, with its `mobile_touch` filter copied to
`~/config/non-packaged/add-ons/input_server/filters/`, at 720×1280 and 1280×800: moving objects
diagonally with the Selection tool (also with the contextual task bar up), a rectangle and a
pencil stroke, scrolling the canvas with the Hand tool, the pages' lists; then the desktop, and
the image's own shell, where a finger scrolls as before.

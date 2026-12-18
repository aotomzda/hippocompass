# Application icon

Hippocompass' current icon is the slim-case compass icon checked in at
`packaging/hippocompass.svg` (800 x 800 `viewBox`, valid standalone SVG). It
replaced the earlier icon and combines the product's compass metaphor with the
hippocampus/brain motif in a warm gold-and-pink palette on a dark face.

Related: [Desktop installation and launcher](installation.md) ·
[Release workflow](../../releases/workflow.md).

## Source of truth

| File | Role |
| --- | --- |
| `packaging/hippocompass.svg` | Canonical icon source committed to the repo. |
| `$XDG_DATA_HOME/icons/hicolor/scalable/apps/hippocompass.svg` (default `~/.local/share/icons/hicolor/scalable/apps/hippocompass.svg`) | Installed copy used by the desktop environment. |
| `packaging/hippocompass.desktop` | Desktop entry referencing the icon via `Icon=hippocompass`. |
| `packaging/install.sh` | Copies the SVG into the hicolor theme directory and refreshes the icon cache. |

## Design

The SVG is a centered, circular compass drawn in an 800 x 800 coordinate
space:

- **Slim compass case:** outer gold rim circle (`r=400`, `#A67608`) with a dark
  inner face (`r=376`, `#261321`). The artwork is clipped to the inner face via
  `clipPath#slimCaseClip` (`r=376`).
- **Brain / hippocampus artwork:** inside the case, a group scaled `1.28`
  around the center (`translate(400,400) scale(1.28) translate(-400,-400)`)
  draws the pink/magenta brain outline (`#F48FB1` with `#F8BBD0` and `#EC407A`
  folding strokes), a light-pink cutaway (`#FCE4EC`), darker cutaway layering
  (`#B95D73`, `#F8BBD0`, `#E48EA3`), and a glowing golden hippocampus
  (`#FFE082` / `#FFD54F` inside `g#hippocampus`, filtered by `goldGlow` with the
  `hippoAura` radial gradient behind it).
- **Depth and glass:** inner shadow ring (`r=376`, stroke `#1F0B18`, opacity
  `0.34`, width `26`) and a diagonal white glass highlight
  (`M 0 0 L 640 0 L 0 640 Z`, opacity `0.06`), both clipped to the case.
- **Bezel markers:** `g#bezel-markers` in `#FFFDE7` — a triangle at the top
  bezel (`400,4 409,21 391,21`) and three small dots (`r=4.5`, opacity `0.88`)
  at the right (`788,400`), bottom (`400,788`), and left (`12,400`).
- **Golden needle:** `g#center-golden-needle` is translated to the center,
  rotated `32` degrees, and carries `needleElev` (drop shadow) plus `goldGlow`.
  The north pointer reaches `y=-358` using `goldLight`
  (`#FFFDE7 -> #FFD54F`) and `goldMid` (`#FFCA28 -> #FF8F00`); the shorter
  south pointer reaches `y=295` with `goldMid` and `#E65100`. The center hub is
  an orange-gold circle (`r=36`, `#FFCA28`) with a cream center (`r=19`,
  `#FFFDE7`).

### Palette summary

| Role | Colors |
| --- | --- |
| Case | Gold rim `#A67608`; dark face `#261321`; inner shadow `#1F0B18` |
| Brain/cutaway | `#F48FB1`, `#F8BBD0`, `#EC407A`, `#FCE4EC`, `#B95D73`, `#E48EA3`, `#D87A88`, `#CE8588`, `#E5A3A3` |
| Hippocampus/glow | `#FFE082`, `#FFD54F`, aura `#FFEE58` / `#FFB300`, highlight `#FFFDE7` |
| Needle | `#FFFDE7`, `#FFD54F`, `#FFCA28`, `#FF8F00`, `#E65100` |
| Bezel markers | `#FFFDE7` |

The icon uses SVG filters (`feDropShadow`, `feGaussianBlur`/`feMerge`) and
gradients/clip paths; keep all `defs` ids intact when editing.

## Installation

`packaging/install.sh` copies the icon to the user's hicolor scalable apps
directory:

```sh
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
ICON_DIR="$DATA_HOME/icons/hicolor/scalable/apps"
cp packaging/hippocompass.svg "$ICON_DIR/hippocompass.svg"
```

It then runs `gtk-update-icon-cache "$DATA_HOME/icons/hicolor"` (and
`update-desktop-database "$DATA_HOME/applications"`) when those tools are
available. The desktop entry sets `Icon=hippocompass`, so the icon appears in
app launchers, window switchers, and the desktop entry after cache refresh /
shell reload.

## Updating the icon

1. Replace `packaging/hippocompass.svg` with the new SVG (keep an explicit
   `viewBox` and valid XML).
2. Validate the file, for example:

   ```sh
   python3 - <<'PY'
   import xml.etree.ElementTree as ET
   root = ET.parse("packaging/hippocompass.svg").getroot()
   print("valid SVG:", root.tag, root.attrib.get("viewBox"))
   PY
   ```

   or `xmllint --noout packaging/hippocompass.svg` when installed.
3. Re-run `./packaging/install.sh` to install the icon, launcher, desktop entry,
   and refresh the caches. For a quick icon-only refresh:

   ```sh
   DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
   cp packaging/hippocompass.svg "$DATA_HOME/icons/hicolor/scalable/apps/hippocompass.svg"
   gtk-update-icon-cache -f "$DATA_HOME/icons/hicolor" 2>/dev/null || true
   update-desktop-database "$DATA_HOME/applications" 2>/dev/null || true
   ```

4. Confirm the installed copy matches the repo (`sha256sum` on both files) and
   reopen the launcher/shell if it cached the old image.

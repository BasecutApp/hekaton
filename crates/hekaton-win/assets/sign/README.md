# Sign art

The "Hekaton is driving" sign (`driving_sign = hands`) draws its mark, ripple, tag and pointer from the files in this folder. They are built into `hekaton.exe` and `hekatond.exe` at compile time (`crates/hekaton-win/build.rs`). Drop the files in and rebuild; no code change.

| What | Files | Format |
|---|---|---|
| Mark (one slow full turn, loops) | `mark/mark_000.png`, `mark/mark_001.png`, ... | 128x128 px RGBA PNG, straight (not premultiplied) alpha, 8 bit. 24 to 48 frames (the loader takes 1 to 96). Frame 0 is the start of the turn; the last frame must lead back into frame 0 |
| Click ripple (plays once per click) | `ripple/ripple_000.png`, `ripple/ripple_001.png`, ... | 256x256 px RGBA PNG, straight alpha, 8 bit. 8 to 16 frames (the loader takes 1 to 64). The last frame should be fully transparent or nearly so |
| Pointer (replaces the arrow, text and hand pointers while Hekaton drives) | `pointer/pointer_32.png`, `pointer/pointer_48.png`, `pointer/pointer_64.png` | Square RGBA PNG, straight alpha, 8 bit, each exactly the size in its name (16 to 256 px are accepted). Hot spot (the pixel that clicks) set by `pointer_hotspot` in 32 px units, scaled for 48 and 64. Windows asks for 32 px at 100% scale, 48 at 150%, 64 at 200%; the exact size is used, else the next larger one shrunk |
| Tag key strip (optional) | `tag/strip.png` | RGBA PNG, straight alpha, any size; scaled into the strip box (`tag_strip_*`, 12 x 44 at 100%), so author it at 2x (24 x 88) or 3x. With no file, a Greek key is drawn in `tag_edge` |
| Tag border (optional) | `tag/border.png` | RGBA PNG, straight alpha, a 9-slice: 4 corners of `tag_border_slice` px, edges between them, middle ignored (leave it clear). Drawn over the plate, under the text. Author it at `tag_border_image_scale` (default 2) image px per screen px. Edges tile (`tag_border_tile: true`) or stretch |
| Tag fonts | `fonts/*.ttf`, `fonts/*.otf`, plus the licence next to each | Loaded from memory for the daemon only: not installed, not visible to other apps, gone when it exits. Name the face in `tag_font` (or `tag_head_font` / `tag_hint_font`) |
| Colours, fonts, tag layout, sizes, timings | `sign.json` | See below |

Rules:
- Names are sorted, so use 3-digit zero-padded numbers with no gaps for the mark and ripple. Only `mark_*.png`, `ripple_*.png`, `pointer_*.png`, `tag/border*.png`, `tag/strip*.png` and `fonts/*.ttf|otf` are read.
- Every frame in a set must be square and the same size. Draw the mark centred: its centre sits on the AI's pointer tip.
- Transparent background. Keep a dark edge (the `edge` colour) round light shapes so they read over white windows.
- Bad art never breaks the sign. A set that breaks a rule is logged once and the drawing code is used instead (placeholder ring, drawn arrow, no border image). A font that does not load, or a face name Windows does not find, falls back to Segoe UI. A unit test (`the_embedded_art_is_usable_or_absent`, `the_default_face_is_used_and_a_missing_face_falls_back`) fails the build check when the files here do not load.
- Variable fonts: Windows' text drawing (GDI) uses only the Regular and Bold styles of a variable font. `Cinzel[wght].ttf` draws 400 and 500 as Regular, 700 and up as Bold; the tag uses 700 for both lines. For Medium, SemiBold or any in-between weight, add that weight's static `.ttf`.
- Every font file must be under the SIL Open Font License (or similar) with its licence file here and a line in `THIRD-PARTY-NOTICES.md` at the repo root.

`sign.json` (lengths are px at 100% scale; the sign multiplies them by the monitor's scale; a missing or out-of-range value keeps its default). The defaults are the approved design (`art/style/sign-spec.md`):

| Key | Meaning | Default |
|---|---|---|
| `mark` | Placeholder ring colour, drawn mark | `#ECE6DA` |
| `edge` | Ink keyline round the ring, the ripple and the drawn pointer | `#100E0C` |
| `tag_background` | Tag plate | `#0B0A09` |
| `tag_text` | Tag line 1 | `#ECE6DA` |
| `tag_hint_text` | Tag line 2 (the stop hint) | `#C9C3B8` |
| `tag_edge` | Tag edge, drawn key strip, placeholder ripple ring | `#C4AA70` |
| `tag_dot` | Blinking dot | `#DECA96` |
| `pointer_top`, `pointer_bottom` | Drawn pointer's gradient (no pointer art) | `#DECA96`, `#A0844E` |
| `tag_font` | Face for both lines (`tag_head_font`, `tag_hint_font` override one each) | `Cinzel` |
| `tag_head_weight`, `tag_hint_weight` | 100 to 900 (see the variable-font note) | 700, 700 |
| `tag_head_px`, `tag_hint_px` | Font size (em) of line 1 and line 2 (6 to 96) | 18, 13 |
| `tag_head_spacing`, `tag_hint_spacing` | Extra px between letters (`tag_letter_spacing` sets both) | 1.0, 1.2 |
| `tag_width`, `tag_height` | Plate size; the width grows to fit `tag_text_x` + the longer line + `tag_text_right` | 300, 64 |
| `tag_alpha` | Plate opacity, 0 to 255 | 245 |
| `tag_radius` | Corner radius; -1 = fully round ends | 4 |
| `tag_border_px` | Edge round the plate in `tag_edge`; 0 = none | 1 |
| `tag_hairline_px`, `tag_hairline_inset` | Optional inner line in `tag_edge`; 0 = none | 0, 5 |
| `tag_text_x` | Left of both lines | 34 |
| `tag_head_baseline`, `tag_hint_baseline` | Baselines of line 1 and line 2 from the plate's top | 29, 50 |
| `tag_text_right` | Room kept right of the longer line | 24 |
| `tag_dot_px`, `tag_dot_right`, `tag_dot_y` | Dot diameter (0 = none), centre from the plate's right edge and top | 6, 14, 17 |
| `tag_strip_x`, `tag_strip_y`, `tag_strip_w`, `tag_strip_h` | Key strip box; `tag/strip.png` is scaled into it, else a Greek key is drawn in `tag_edge`; w or h 0 = none | 10, 10, 12, 44 |
| `tag_margin` | Distance from the monitor's bottom and right edges | 16 |
| `tag_border_slice`, `tag_border_image_scale`, `tag_border_tile` | Optional `tag/border.png` 9-slice | 16, 2, `true` |
| `pointer_hotspot` | `{"32": [x, y], "48": [x, y], "64": [x, y]}` in each image's own pixels, or `[x, y]` for 32 (scaled) | `{"32": [3, 3], "48": [4, 4], "64": [4, 4]}` |
| `mark_px` | Mark size on screen (16 to 256) | 64 |
| `ripple_px` | Ripple size on screen (16 to 512) | 128 |
| `turn_seconds` | One full turn of the mark (1 to 120) | 8 |
| `ripple_ms` | One ripple (100 to 3000) | 400 |

The tag is a plate with the key strip at the left, line 1 over line 2 starting at `tag_text_x` on their baselines, and the dot at the top right; text is drawn with Windows GDI (anti-aliased, no ClearType on a see-through window). Frames are scaled from the master size to the display size with an area average, so a 128 px master shows sharp at 64 px on 100% and 200% screens.

# macumba compared

macumba is an alternative to Potrace and VTracer for its niche, not a
competitor as a general-purpose vectorizer. It does not try to trace
arbitrary photos, logos, text or line art. It is specialized for
mono-pictograms and flat color graphics — especially AI-generated
ones — where it adds what general tracers do not: AI-noise cleanup,
negative-space and semantic-detail protection, icon normalization
(`currentColor`, padding, square viewBox) and per-conversion quality
metrics.

All numbers below are medians measured by the author on his own
graphics; they describe this niche, not vectorizers in general.

## Mono: macumba vs Potrace vs VTracer

The author's 24-image mono-pictogram set (512×512, same normalization
for both tools):

| tool | IoU | IoU at 32 px | SVG size | path commands |
|---|---|---|---|---|
| macumba Mono | 0.9893 | 0.9909 | 4.5 KB | 235 |
| Potrace | 0.9914 | 0.9918 | 6.0 KB | 190 |

IoU is the overlap between the rendered SVG silhouette and the source
silhouette (1.0 = identical); "IoU at 32 px" measures the same at
icon display size. Potrace remains the slightly more faithful pure
tracer with fewer path commands; macumba produces smaller files and
handles the icon-specific cleanup and normalization around the trace —
removing generation noise, protecting small negative-space details,
one `currentColor` path on a normalized square canvas.

VTracer was measured earlier on a different, 22-image set, so its
numbers are not directly comparable to the table above: median IoU
0.9668 at 15.0 KB. It is fast and general-purpose, but on this kind of
graphic it was both heavier and less faithful than macumba and
Potrace.

Speed: the Rust Mono engine converts a 512×512 pictogram in about
28 ms, so batch conversion of icon sets is effectively instant, in
the CLI, Python and the browser alike.

### Mono examples

Source PNGs and macumba Mono SVGs (one `currentColor` path each).
The SVGs scale losslessly — open one and zoom.

| subject | source | macumba Mono | SVG size |
|---|---|---|---|
| Fisherman | <img src="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-211518-c018_00013.png" width="220" alt="Fisherman source PNG"> | <img src="images/mono/mono-fisherman.svg" width="220" alt="Fisherman, macumba Mono SVG"> | 3,717 B |
| Cat | <img src="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-213348-0bd8_00019.png" width="220" alt="Cat source PNG"> | <img src="images/mono/mono-cat.svg" width="220" alt="Cat, macumba Mono SVG"> | 3,384 B |
| Hug | <img src="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-221443-763f_00009.png" width="220" alt="Hug source PNG"> | <img src="images/mono/mono-hug.svg" width="220" alt="Hug, macumba Mono SVG"> | 1,763 B |
| Light bulb | <img src="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-222259-574b_00016.png" width="220" alt="Light bulb source PNG"> | <img src="images/mono/mono-lightbulb.svg" width="220" alt="Light bulb, macumba Mono SVG"> | 1,850 B |
| City traffic | <img src="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-230759-33b9_00004.png" width="220" alt="City traffic source PNG"> | <img src="images/mono/mono-city-traffic.svg" width="220" alt="City traffic, macumba Mono SVG"> | 5,565 B |

## Color: flat graphics

Macumba Color is work in progress and still unstable. It quantizes
the palette (max 14 colors), separates the dark outline as the top
layer, merges small noise regions, tucks fills under the outline and
traces every region with the Mono core. Semantic detail protection
keeps small high-contrast details — panda eyes, a smartwatch screen —
from being merged away or absorbed into the outline.

Measured on the author's 59 flat AI-generated graphics (512×512,
golden fixtures in `tests/fixtures/color/`):

| metric | median | mean | range |
|---|---|---|---|
| SVG size | 17,353 B | 17,847 B | 7,359–26,868 B |
| path commands | 1,363 | 1,421 | 516–2,393 |
| colors | 11 | 11.1 | 6–14 |
| regions | 673 | 694 | 285–1,322 |
| silhouette IoU | 0.9899 | 0.9896 | 0.9794–0.9953 |
| color MAE | 8.84 | 9.05 | 4.84–15.62 |

Color MAE is the mean absolute per-channel color error of the
rendered SVG against the source (0 = identical). Files are much
larger than Mono output: generation noise fragments the palette into
hundreds of regions, and boundary complexity of the large layers and
the outline drives the size. Fine patterns (gingham, lattice) can
collapse to solid fills, and gradients are quantized away — flat
graphics with solid colors and a clear outline work best.

### Color examples

Source PNGs and Macumba Color SVGs. The panda's eyes survive thanks
to semantic detail protection.

| subject | source | Macumba Color | SVG size | silhouette IoU | color MAE |
|---|---|---|---|---|---|
| Ramen | <img src="../tests/fixtures/color/stylo-flat_20261227-214841-d09f_a-bowl-of-ramen-with-wavy-noodles-lifted-by-chopsticks_00001.png" width="220" alt="Ramen source PNG"> | <img src="images/color/color-ramen.svg" width="220" alt="Ramen, Macumba Color SVG"> | 26,868 B | 0.9916 | 11.34 |
| Panda | <img src="../tests/fixtures/color/stylo-flat_20261227-213534-61a4_a-black-and-white-panda-eating-green-bamboo-stalks-4_00001.png" width="220" alt="Panda source PNG"> | <img src="images/color/color-panda.svg" width="220" alt="Panda, Macumba Color SVG"> | 19,985 B | 0.9913 | 5.60 |
| Hot-air balloon | <img src="../tests/fixtures/color/stylo-flat_20261227-213534-61a4_a-hot-air-balloon-with-red-3_00001.png" width="220" alt="Hot-air balloon source PNG"> | <img src="images/color/color-hot-air-balloon.svg" width="220" alt="Hot-air balloon, Macumba Color SVG"> | 7,359 B | 0.9916 | 8.21 |
| Lighthouse | <img src="../tests/fixtures/color/stylo-flat_20261227-214841-d09f_a-red-and-white-striped-lighthouse-on-grey-rocks-beside-teal_00001.png" width="220" alt="Lighthouse source PNG"> | <img src="images/color/color-lighthouse.svg" width="220" alt="Lighthouse, Macumba Color SVG"> | 11,107 B | 0.9912 | 8.28 |
| Wizard | <img src="../tests/fixtures/color/stylo-flat_20261227-214841-d09f_a-wizard-in-a-purple-star-patterned-robe-and-pointed-hat-hol-2_00001.png" width="220" alt="Wizard source PNG"> | <img src="images/color/color-wizard.svg" width="220" alt="Wizard, Macumba Color SVG"> | 17,938 B | 0.9912 | 9.81 |

## When to use what

- **macumba Mono** — black-and-white pictograms and silhouettes you
  want as small, normalized, recolorable icons, in batch, with
  quality metrics per file.
- **Macumba Color** — flat illustrations with solid colors and a
  dark outline, accepting larger files and work-in-progress quality.
- **Potrace** — the most faithful pure black-and-white trace, when
  icon normalization and cleanup around the trace do not matter.
- **VTracer** — general-purpose color tracing of arbitrary images,
  photos included.

See [usage.md](usage.md) for installation and every interface.

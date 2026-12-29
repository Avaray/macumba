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

The same five source PNGs traced by all three tools. Potrace 1.16
with default settings (`potrace -s` on a threshold-128 bitmap);
VTracer 1.1.0 with its black-and-white preset. macumba was run
with `--preserve-framing`, so all three keep the source framing and
line up with the PNG; macumba's default icon normalization (square
canvas, padding) is deliberately not used in this comparison.

Presentation note: the tables below show PNG previews, every one
rendered at exactly 512×512 on a white background, so all columns
line up at identical dimensions everywhere, including the GitHub
mobile app (which ignores HTML sizing on SVG images). Clicking a
preview opens the actual SVG file in `docs/images/`; those example
SVGs carry an added white background (and black fill for Mono) so
they stay visible on GitHub's dark theme. That is documentation
dressing only — macumba itself emits a transparent, `currentColor`
icon. Sizes in the statistics tables are the SVG files, background
included.

| subject | source PNG | macumba Mono | Potrace | VTracer |
|---|---|---|---|---|
| Fisherman | <a href="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-211518-c018_00013.png"><img src="images/mono/mono-fisherman-source-preview.png" width="170" height="170" alt="Fisherman source PNG"></a> | <a href="images/mono/mono-fisherman.svg"><img src="images/mono/mono-fisherman-preview.png" width="170" height="170" alt="Fisherman, macumba Mono SVG"></a> | <a href="images/mono/mono-fisherman-potrace.svg"><img src="images/mono/mono-fisherman-potrace-preview.png" width="170" height="170" alt="Fisherman, Potrace SVG"></a> | <a href="images/mono/mono-fisherman-vtracer.svg"><img src="images/mono/mono-fisherman-vtracer-preview.png" width="170" height="170" alt="Fisherman, VTracer SVG"></a> |
| Cat | <a href="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-213348-0bd8_00019.png"><img src="images/mono/mono-cat-source-preview.png" width="170" height="170" alt="Cat source PNG"></a> | <a href="images/mono/mono-cat.svg"><img src="images/mono/mono-cat-preview.png" width="170" height="170" alt="Cat, macumba Mono SVG"></a> | <a href="images/mono/mono-cat-potrace.svg"><img src="images/mono/mono-cat-potrace-preview.png" width="170" height="170" alt="Cat, Potrace SVG"></a> | <a href="images/mono/mono-cat-vtracer.svg"><img src="images/mono/mono-cat-vtracer-preview.png" width="170" height="170" alt="Cat, VTracer SVG"></a> |
| Hug | <a href="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-221443-763f_00009.png"><img src="images/mono/mono-hug-source-preview.png" width="170" height="170" alt="Hug source PNG"></a> | <a href="images/mono/mono-hug.svg"><img src="images/mono/mono-hug-preview.png" width="170" height="170" alt="Hug, macumba Mono SVG"></a> | <a href="images/mono/mono-hug-potrace.svg"><img src="images/mono/mono-hug-potrace-preview.png" width="170" height="170" alt="Hug, Potrace SVG"></a> | <a href="images/mono/mono-hug-vtracer.svg"><img src="images/mono/mono-hug-vtracer-preview.png" width="170" height="170" alt="Hug, VTracer SVG"></a> |
| Light bulb | <a href="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-222259-574b_00016.png"><img src="images/mono/mono-lightbulb-source-preview.png" width="170" height="170" alt="Light bulb source PNG"></a> | <a href="images/mono/mono-lightbulb.svg"><img src="images/mono/mono-lightbulb-preview.png" width="170" height="170" alt="Light bulb, macumba Mono SVG"></a> | <a href="images/mono/mono-lightbulb-potrace.svg"><img src="images/mono/mono-lightbulb-potrace-preview.png" width="170" height="170" alt="Light bulb, Potrace SVG"></a> | <a href="images/mono/mono-lightbulb-vtracer.svg"><img src="images/mono/mono-lightbulb-vtracer-preview.png" width="170" height="170" alt="Light bulb, VTracer SVG"></a> |
| City traffic | <a href="../tests/fixtures/mono-24/input/stylo-mono-sft-diverse_20261226-230759-33b9_00004.png"><img src="images/mono/mono-city-traffic-source-preview.png" width="170" height="170" alt="City traffic source PNG"></a> | <a href="images/mono/mono-city-traffic.svg"><img src="images/mono/mono-city-traffic-preview.png" width="170" height="170" alt="City traffic, macumba Mono SVG"></a> | <a href="images/mono/mono-city-traffic-potrace.svg"><img src="images/mono/mono-city-traffic-potrace-preview.png" width="170" height="170" alt="City traffic, Potrace SVG"></a> | <a href="images/mono/mono-city-traffic-vtracer.svg"><img src="images/mono/mono-city-traffic-vtracer-preview.png" width="170" height="170" alt="City traffic, VTracer SVG"></a> |

Per-graphic statistics: file size / path commands / IoU, rendered
at 512×512 in the source framing, so IoU is directly comparable
across the three tools. macumba also deliberately removes
generation noise, which can lower fidelity to the noisy source
while improving the icon.

| subject | macumba Mono | Potrace | VTracer |
|---|---|---|---|
| Fisherman | 3,108 B / 346 / 0.9936 | 5,273 B / 99 / 0.9878 | 12,576 B / 464 / 0.9636 |
| Cat | 2,754 B / 277 / 0.9956 | 3,987 B / 64 / 0.9915 | 7,652 B / 278 / 0.9802 |
| Hug | 2,071 B / 170 / 0.9974 | 2,298 B / 19 / 0.9951 | 5,996 B / 206 / 0.9806 |
| Light bulb | 1,646 B / 172 / 0.9982 | 2,324 B / 40 / 0.9934 | 6,268 B / 219 / 0.9847 |
| City traffic | 4,270 B / 635 / 0.9959 | 7,895 B / 256 / 0.9920 | 17,141 B / 729 / 0.9788 |
| **median** | **2,754 B / 277 / 0.9959** | **3,987 B / 64 / 0.9920** | **7,652 B / 278 / 0.9802** |

On these five, macumba makes the smallest files and tracks the
source silhouette most closely; Potrace uses by far the fewest path
commands (its curve fitting is the most economical of the three,
as the mono-24 benchmark above also shows); VTracer in
black-and-white mode is the heaviest and least faithful here.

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

### Color examples: macumba vs Potrace vs VTracer

The same five source PNGs traced by Macumba Color
(`--preserve-framing`, default palette of max 14 colors) and by
VTracer 1.1.0 with its poster preset (color clustering,
`color_precision` 8, `filter_speckle` 4, `layer_difference` 16,
spline mode). Potrace traces black-and-white only, so its column
shows the threshold-128 silhouette of the same graphic — light
colors drop out, which is why its IoU here is low; it is included
for completeness, not as a color result. All examples keep the
source framing; as in the Mono table, the images shown are
512×512 PNG previews and clicking one opens the SVG. The panda's eyes
survive in macumba thanks to semantic detail protection.

| subject | source PNG | Macumba Color | Potrace (BW only) | VTracer |
|---|---|---|---|---|
| Ramen | <a href="../tests/fixtures/color/stylo-flat_20261227-214841-d09f_a-bowl-of-ramen-with-wavy-noodles-lifted-by-chopsticks_00001.png"><img src="images/color/color-ramen-source-preview.png" width="170" height="170" alt="Ramen source PNG"></a> | <a href="images/color/color-ramen.svg"><img src="images/color/color-ramen-preview.png" width="170" height="170" alt="Ramen, Macumba Color SVG"></a> | <a href="images/color/color-ramen-potrace.svg"><img src="images/color/color-ramen-potrace-preview.png" width="170" height="170" alt="Ramen, Potrace black-and-white SVG"></a> | <a href="images/color/color-ramen-vtracer.svg"><img src="images/color/color-ramen-vtracer-preview.png" width="170" height="170" alt="Ramen, VTracer SVG"></a> |
| Panda | <a href="../tests/fixtures/color/stylo-flat_20261227-213534-61a4_a-black-and-white-panda-eating-green-bamboo-stalks-4_00001.png"><img src="images/color/color-panda-source-preview.png" width="170" height="170" alt="Panda source PNG"></a> | <a href="images/color/color-panda.svg"><img src="images/color/color-panda-preview.png" width="170" height="170" alt="Panda, Macumba Color SVG"></a> | <a href="images/color/color-panda-potrace.svg"><img src="images/color/color-panda-potrace-preview.png" width="170" height="170" alt="Panda, Potrace black-and-white SVG"></a> | <a href="images/color/color-panda-vtracer.svg"><img src="images/color/color-panda-vtracer-preview.png" width="170" height="170" alt="Panda, VTracer SVG"></a> |
| Hot-air balloon | <a href="../tests/fixtures/color/stylo-flat_20261227-213534-61a4_a-hot-air-balloon-with-red-3_00001.png"><img src="images/color/color-hot-air-balloon-source-preview.png" width="170" height="170" alt="Hot-air balloon source PNG"></a> | <a href="images/color/color-hot-air-balloon.svg"><img src="images/color/color-hot-air-balloon-preview.png" width="170" height="170" alt="Hot-air balloon, Macumba Color SVG"></a> | <a href="images/color/color-hot-air-balloon-potrace.svg"><img src="images/color/color-hot-air-balloon-potrace-preview.png" width="170" height="170" alt="Hot-air balloon, Potrace black-and-white SVG"></a> | <a href="images/color/color-hot-air-balloon-vtracer.svg"><img src="images/color/color-hot-air-balloon-vtracer-preview.png" width="170" height="170" alt="Hot-air balloon, VTracer SVG"></a> |
| Lighthouse | <a href="../tests/fixtures/color/stylo-flat_20261227-214841-d09f_a-red-and-white-striped-lighthouse-on-grey-rocks-beside-teal_00001.png"><img src="images/color/color-lighthouse-source-preview.png" width="170" height="170" alt="Lighthouse source PNG"></a> | <a href="images/color/color-lighthouse.svg"><img src="images/color/color-lighthouse-preview.png" width="170" height="170" alt="Lighthouse, Macumba Color SVG"></a> | <a href="images/color/color-lighthouse-potrace.svg"><img src="images/color/color-lighthouse-potrace-preview.png" width="170" height="170" alt="Lighthouse, Potrace black-and-white SVG"></a> | <a href="images/color/color-lighthouse-vtracer.svg"><img src="images/color/color-lighthouse-vtracer-preview.png" width="170" height="170" alt="Lighthouse, VTracer SVG"></a> |
| Wizard | <a href="../tests/fixtures/color/stylo-flat_20261227-214841-d09f_a-wizard-in-a-purple-star-patterned-robe-and-pointed-hat-hol-2_00001.png"><img src="images/color/color-wizard-source-preview.png" width="170" height="170" alt="Wizard source PNG"></a> | <a href="images/color/color-wizard.svg"><img src="images/color/color-wizard-preview.png" width="170" height="170" alt="Wizard, Macumba Color SVG"></a> | <a href="images/color/color-wizard-potrace.svg"><img src="images/color/color-wizard-potrace-preview.png" width="170" height="170" alt="Wizard, Potrace black-and-white SVG"></a> | <a href="images/color/color-wizard-vtracer.svg"><img src="images/color/color-wizard-vtracer-preview.png" width="170" height="170" alt="Wizard, VTracer SVG"></a> |

Per-graphic statistics: file size / path commands / silhouette
IoU / color MAE, rendered at 512×512 in the source framing
(foreground = pixels with any channel below 235). Potrace has no
color MAE: it traces the black-and-white silhouette only. These MAE values
are not the same measurement as the 59-fixture table above, which
uses macumba's normalized icon framing.

| subject | Macumba Color | Potrace (BW only) | VTracer |
|---|---|---|---|
| Ramen | 21,658 B / 2,511 / 0.9720 / 5.12 | 15,095 B / 313 / 0.5517 / — | 124,745 B / 5,272 / 0.9564 / 6.89 |
| Panda | 17,354 B / 2,317 / 0.9842 / 4.24 | 5,399 B / 93 / 0.9048 / — | 45,209 B / 1,906 / 0.9627 / 4.09 |
| Hot-air balloon | 7,335 B / 744 / 0.9945 / 4.01 | 8,662 B / 215 / 0.5595 / — | 38,659 B / 1,674 / 0.9864 / 3.68 |
| Lighthouse | 9,681 B / 1,361 / 0.9890 / 3.96 | 10,975 B / 225 / 0.5233 / — | 42,707 B / 1,836 / 0.9884 / 3.11 |
| Wizard | 15,403 B / 1,935 / 0.9899 / 4.56 | 8,373 B / 122 / 0.8233 / — | 94,752 B / 4,079 / 0.9785 / 5.96 |
| **median** | **15,403 B / 1,935 / 0.9890 / 4.24** | **8,662 B / 215 / 0.5595 / —** | **45,209 B / 1,906 / 0.9785 / 4.09** |

VTracer keeps more of the source's color detail (slightly lower
median MAE) but at roughly three times the file size: it traces
the generation noise along with the graphic. Macumba quantizes to
at most 14 colors, merges noise regions and protects semantic
details, which trades a little color fidelity for much smaller,
cleaner icons and a closer silhouette.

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

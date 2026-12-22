# How films are graded, and what fuji2lr takes from it

This is the research behind `src/tools`: what the machines in a grading suite do, in the
words of the people who run them and the firms that build them, and how each idea is modelled
here. Sources are listed at the end; where colourists disagree, that is said.

## The machines

Feature films and high-end television are finished on a handful of systems. Colourists on
the Lowepost and Creative COW forums name the same ones again and again: FilmLight
**Baselight**, Blackmagic **DaVinci Resolve**, Autodesk **Lustre**, and, less often, Nucoda,
Mistika, Rio and Scratch. The large facilities run more than one, and working colourists
move between them. Their common advice is that the fundamentals carry over and the system
matters less than the hand on it. So the question for fuji2lr is not which machine to copy
but which ideas all of them share.

Those ideas come from three places, and each left a set of controls behind.

### 1. The film lab: printer lights

Before any of this was digital, a colour timer set three lamps. A film printer exposes the
print through red, green and blue light, each on a scale of about 50 **printer points**. A
point is 0.025 log exposure, so twelve points double the light: one stop. That was the whole
grade: brighter or darker, and a colour balance.

It survives as the **Offset** control (Resolve), **Exposure** in Baselight's Film Grade and
the printer-light keys in Lustre, and many colourists still build a grade on it first. On
Roger Deakins's forum, cinematographers describe translating the lab's scale into digital
timing, and note that offset on log-encoded film scans changes density roughly the way
printing did.

*In fuji2lr:* `exposure` (stops) and `printer_lights` (points for red, green and blue,
twelve to a stop). Both work in linear light, and added light rolls off into white instead
of clipping, as film's shoulder does.

### 2. The telecine: lift, gamma, gain

The colourist's job began at the telecine, turning film into a video signal. Its controls
were **lift** (the black level), **gain** (the white level), **gamma** (a power curve
between them) and saturation, each for red, green and blue, shown as three colour wheels
with a master ring. This is still the picture most people have of grading. It was built for
a standard-range video signal with black and white as its anchors.

The ASC's Color Decision List, the industry's exchange format for a primary grade, is the
same idea as ten numbers: slope, offset and power for each channel (output = (input × slope
+ offset) ^ power), then one saturation.

*In fuji2lr:* `lift`, `gamma`, `gain` and `offset` wheels, each a push toward a hue plus a
master level, working on the displayed signal as the telecine did. Gain is the CDL's slope,
offset its offset, and gamma the inverse of its power.

### 3. The digital intermediate: film-style and zone tools

When films began to be scanned, graded and recorded back to film (around 2000), tools were
shaped for log-encoded scans viewed through a print-film emulation: exposure, **contrast
about a pivot**, saturation, and shadows/midtones/highlights limited by pivot points
(Baselight's Film Grade, the Log wheels in Resolve and Lustre).

The newest primaries drop the video signal altogether. Baselight's **Base Grade** and
Resolve's **HDR wheels** split the picture into brightness **zones**, each with a pivot and
a falloff measured in stops, and give each zone its own exposure, balance and saturation.
Base Grade works in a perceptual lightness-and-two-colour-axes model so that a change looks
equally strong across hues, and adds **flare**: stray light that lifts or deepens the blacks
without moving the rest.

*In fuji2lr:* `contrast` and `pivot`; `flare`; and a zone is a node whose selection is a
luminance range with a soft edge. The work is done in OkLab, a perceptual space of the same
shape (lightness and two colour axes).

## Secondaries: working on part of the picture

A primary changes the whole frame. A **secondary** changes part of it, and this is where a
finished grade differs from a filter. Every system offers the same ways to say which part.

**Qualifiers (keyers).** A key pulled from the pixels' own hue, saturation and luminance:
Resolve's HSL qualifier, Lustre's Diamond keyer, Baselight's Hue Angle. Each component is a
range with a soft edge. Colourists' standing advice: a luminance-only key is often the
cleanest; widen the hue before fiddling with the rest; and always soften the result. Matte
controls then clean it up: clip the black and white ends, blur, grow or shrink.

**Curves by hue, lightness and saturation.** Hue vs Hue, Hue vs Sat, Hue vs Lum, Lum vs Sat
and Sat vs Sat: flat lines across the range that are pulled up or down where a change is
wanted. Lum vs Sat is the film-like way to handle colour (thin it toward white, as negative
does); Sat vs Sat reins in only the loudest colours. The advice is a soft shape and few
points.

**Vectors.** Six-vector and Hue Shift controls (Baselight), the Color Warper and ColorSlice
(Resolve), X Grade (Baselight): pick a colour and move its hue, saturation or **density**.
Density is subtractive saturation: a more saturated colour gets darker, as a dye does,
instead of brighter as on a video signal.

**Windows.** Shapes with soft edges (circle, gradient, polygon), tracked to the shot: a pool
of light on a face, a darkened sky, a vignette.

**Machine-learned mattes.** Resolve's **Magic Mask** isolates a person or object from a
click; its **Depth Map** estimates distance from the camera so the background can be graded
apart from the foreground; Baselight's Face Track follows faces, and its Bokeh takes a depth
matte. A commonly described move: isolate the background by depth, bring it down a little
and cool it, so the subject separates.

**Outside.** Whatever selects a region, the inverse is one step away: Resolve's Outside node
grades everything a key or window left out, which is how "brighten the face" becomes
"darken everything else".

*In fuji2lr:* a node's `select` holds a key (`hue`, `saturation`, `luminance`), a `window`,
`subject` or `background`, a `depth` range, and `outside` or `invert`, with `clean` and
`feather` to finish the matte; the curves and vector tools are part of every node's
correction. The subject comes from U²-Net and the depth from MiDaS, two small networks run
on the photo; `from: photo` keys from the photo as it was before the film simulation, the
colourist's habit of pulling keys from a clean picture and adding the look afterwards.

## How a grade is put together

Colourists describe a fixed order, and many apply the same node tree to every shot:

1. **Normalise and balance**: exposure, then contrast, then colour balance, each its own
   node, mostly with offset. One idea per node.
2. **Secondaries**: skin, sky, foliage (the memory colours people judge a picture by), and
   shapes that direct the eye. Skin is kept on the **skin-tone line**; pushing the
   background toward the complementary teal is what makes "teal and orange" separate a
   person from a scene.
3. **The look**: built under a show LUT or a **print-film emulation** (Kodak 2383 is the one
   left standing), so that every correction above is seen through it.
4. **Texture**: halation, bloom and grain, each on its own node.

*In fuji2lr:* a recipe's film simulation and settings are the normalised picture; its
`grade` nodes run in order on top, `glow` and `halation` among them; its `lut` (a print
stock or toning) goes on last, over them. The Studio Grades in `recipes/recipes.yaml` are
node trees in this order.

## What this is not

fuji2lr grades a finished photograph (a camera JPEG), which is display-referred. A grading
suite works on scene-referred log or raw data with far more range, under a colour-managed
output transform. The controls here behave like their namesakes, but a stop of exposure on a
JPEG can't recover a clipped sky the way it can on a raw file.

## Where each idea lives

| Idea | In a recipe | In the code |
| --- | --- | --- |
| Printer lights, exposure, flare | `printer_lights`, `exposure`, `flare` | `tools/correction.rs` |
| Lift, gamma, gain, offset | `lift`, `gamma`, `gain`, `offset` | `tools/correction.rs` |
| Contrast about a pivot, custom curve | `contrast`, `pivot`, `tone_curve` | `tools/correction.rs`, `tools/curve.rs` |
| Qualifier and matte finesse | `select.hue`, `.saturation`, `.luminance`, `.clean`, `.feather` | `tools/key.rs`, `tools/mod.rs` |
| Hue, lum and sat curves; vectors; density | `hue_vs_*`, `lum_vs_sat`, `sat_vs_*`, `hue_shift`, `hue_squeeze`, `density` | `tools/correction.rs` |
| Windows, outside | `select.window`, `.outside`, `.invert` | `tools/matte.rs`, `tools/mod.rs` |
| Subject mask, depth map | `select.subject`, `.background`, `.depth` | `tools/analyse.rs` |
| Halation, glow, depth-of-field blur | `halation`, `glow`, `blur` | `tools/effects.rs` |
| Print-film emulation last | `lut` | `grade.rs` |

Not here yet: tracking (stills don't move), a show LUT under which nodes are judged while
grading, texture tools that work by frequency, and any of it inside a Lightroom preset.

## Sources

Forums and interviews:

- Lowepost forum, "Baselight vs. DaVinci Resolve" and "Baselight bypasses lift, gamma and
  gain" (FilmLight's Andy Minuth and Daniele Siragusano on Base Grade):
  <https://lowepost.com/forums/topic/258-baselight-vs-davinci-resolve/>,
  <https://lowepost.com/forums/topic/67-baselight-bypasses-lift-gamma-and-gain/>
- Creative COW forums, DaVinci Resolve (Lustre and Resolve in Hollywood DI; pulling keys):
  <https://creativecow.net/?p=1974700>, <https://creativecow.net/?p=1946132>
- Roger Deakins forum, "Printer Lights and Digital":
  <https://www.rogerdeakins.com/?p=187460>
- r/cinematography and r/colorists threads on film emulation node trees (negative, print,
  halation and grain as separate nodes)
- Frame.io Insider: "Get to Grips with Resolve's Most Important Nodes: Serial, Parallel, and
  Outside"
  <https://blog.frame.io/2023/05/22/davinci-resolve-most-important-nodes-serial-parallel-outside/>;
  "The 5 Most Underrated DaVinci Resolve Tools" <https://blog.frame.io/?p=10166>; "EFILM
  Colorist Mitch Paulson Demystifies the Digital Intermediate Process"
  <https://blog.frame.io/2019/03/04/mitch-paulson-efilm/>
- The Skool "Color Grading Vault" write-up of depth-map background grading:
  <https://www.skool.com/the-color-grading-vault-3449/3-ai-features-in-davinci-resolve-19-that-turn-you-into-a-one-person-studio>

Manufacturers and references:

- Digital Production, "Base Grade and the evolution of colour grading" (video, film and
  base grade operators):
  <https://digitalproduction.com/2017/04/01/basegrade-and-the-evolution-of-colour-grading/>
- FilmLight, Baselight 6.0 datasheet (X Grade, Chromogen, Hue Angle, Face Track, Bokeh):
  <https://www.filmlight.ltd.uk/pdf/datasheets/FL-BL-DS-1019-Baselight60.pdf>
- Blackmagic Design, DaVinci Resolve colour page and reference manual (qualifier, matte
  finesse, hue curves, Depth Map): <https://www.blackmagicdesign.com/products/davinciresolve/color>
- Wikipedia, "Printer point" <https://en.wikipedia.org/wiki/Printer_point> and "ASC CDL"
  <https://en.wikipedia.org/wiki/ASC_CDL>; Blender manual, Color Balance node (the lift,
  gamma, gain and slope, offset, power formulas)
- Elements, "Using the new Depth Map feature in DaVinci Resolve 18":
  <https://elements.tv/blog/using-the-new-depth-map-feature-in-davinci-resolve-18/>
- Kodak, VISION Color Print Film 2383 data sheet
- Adobe, "Why you should try orange and teal color grading":
  <https://www.adobe.com/creativecloud/video/hub/features/why-use-orange-teal-grading>

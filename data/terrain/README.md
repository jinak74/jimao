# JIMAO ice surface

`ice-surface.png` originated in an OpenAI ImageGen generation made for this project. The generated image is the source for `jim_ice.mix`. `generate_ice.py` lays that texture onto new diamonds, adds frost and fractures, composes shore transitions, and encodes the result into 240 indexed terrain tiles. It uses the player's `ISOSNO.PAL` as a compatibility palette at authoring time. The archive contains the new images, cell topology fields, and depth planes.

## Generation prompt

Create a new original square raster material swatch for JIMAO, an original near-future RTS. Production texture source only. Scene: a frozen arctic blackwater lake at dusk seen in fully orthographic straight-down view, no horizon or directional perspective. Cold slate blue, desaturated petrol blue and muted gray turquoise in a narrow mid-value range, dusty white frost that stays subtle. Smooth hard ice with quiet glacial striations and cloudy grain, fine hairline fracture traces at very low contrast, a handful of faint trapped bubbles. Texture evenly distributed with no prominent single focal point. No shoreline, no snowdrifts, no objects, no humans, no text, no frame, no interface, no grid, no labels, no replicated game tiles. Edge-to-edge material that remains legible as blue ice when downsampled into 60 x 30 isometric tactical terrain tiles. Use a calm understated realistic art direction and minimal contrast, with fine surface information extending to all edges.

## Rebuild

Install Pillow, extract `ISOSNO.PAL` from a local game installation, then run `python data/terrain/generate_ice.py --palette /path/to/ISOSNO.PAL` from the project root.

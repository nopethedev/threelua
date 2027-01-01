# Graphics

A new scene already has a sky, sun, soft shadows, ambient occlusion, bloom and tone mapping. Everything below is optional tuning.

## Materials

![Every built-in material](images/materials.png)

Each part has a `Material` and a `Color`. `Roughness` and `Metallic` are automatic and can be set by hand. `Emissive` above 1 makes a part glow.

For your own textures, put a `SurfaceAppearance` in the part with `ColorMap`, `NormalMap`, `RoughnessMap` and `MetalnessMap`.

`MeshPart` shows models from `.glb`, `.gltf` and `.obj` files. Animations inside the files are not played.

## Lights

The sun and moon come from `Lighting`; `ClockTime` moves them. `PointLight` and `SpotLight` go inside parts. Set `Shadows = true` only on the lights that need it: a point light with shadows draws the scene six more times.

```lua
Lighting.ClockTime = 19.5
Lighting.FogDensity = 0.01
Lighting.Exposure = 0.5
```

`Sky` controls clouds, stars and the size of sun and moon, or replaces the sky with a panorama image.

## Quality, 4K and HDR

**File > Project settings** has:

- **Quality**: Low, Medium, High or Ultra. This sets shadow resolution, anti-aliasing and texture size.
- **Render scale**: 1 draws at the window's own resolution, so a 4K screen gets 4K. Less is faster, more is smoother.
- **HDR output**: for HDR displays. It falls back to normal output when the display or driver has no HDR mode.

Lighting is always calculated in HDR and then mapped to the screen by `Lighting.Tonemap`.

## Keeping it fast

- Objects sharing the same mesh and material are drawn together. Reuse them.
- Anchor everything that does not need to move.
- Keep the number of lights with shadows low.
- F9 in a running game shows frame time and draw counts in the window title.

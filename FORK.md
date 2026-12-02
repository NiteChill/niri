# This fork

niri (https://github.com/niri-wm/niri) with a few changes on top, kept on the
`custom` branch (the default). `main` mirrors upstream untouched.

Each change is a single commit on top of upstream's `main`, rebased on every
update, so the history always reads "upstream, then our changes". The last
commit holds the fork's own files: this one and `niri-update`.

## Using it

### First install

1. Install niri from your distribution as usual (on Fedora:
   `sudo dnf install niri`, or the yalter/niri-git COPR). Keep it installed:
   it provides the login session, `niri-session` and the systemd service. Only
   its binary gets replaced.
2. Install Rust (https://rustup.rs) and niri's build dependencies (Fedora
   names, from niri's Getting Started page):
   ```sh
   sudo dnf install gcc libudev-devel libgbm-devel libxkbcommon-devel wayland-devel \
     libinput-devel dbus-devel systemd-devel libseat-devel pipewire-devel pango-devel \
     cairo-gobject-devel clang libdisplay-info-devel
   ```
3. Clone the fork and add upstream:
   ```sh
   git clone https://github.com/NiteChill/niri.git ~/Programming/Personal/niri
   cd ~/Programming/Personal/niri
   git remote add upstream https://github.com/niri-wm/niri.git
   ```
4. Put `niri-update` on your PATH as a link, so it stays the repo's copy:
   ```sh
   ln -s ~/Programming/Personal/niri/niri-update ~/.local/bin/niri-update
   ```
5. Run `niri-update`, then log out and back in.

### Updating

```sh
sudo dnf upgrade   # the package: session files, service
niri-update        # niri itself, with our changes
```

`niri-update`:

- fetches upstream's `main` and rebases `custom` onto it;
- pushes both branches to the fork (`custom`, and `main` as a mirror);
- builds with `cargo build --release --locked` (upstream's exact dependency
  versions) and installs the binary to `/usr/local/bin/niri`, asking for your
  password. Your session runs `niri` through PATH, where `/usr/local/bin`
  comes before `/usr/bin`, so the next login uses it;
- does nothing if the installed build is already the latest (`niri --version`
  names the commit it was built from).

Log out and back in after an install to use it.

The special cases:

- **Upstream merged all our changes:** only the fork's own files are left on
  top, so it deletes `/usr/local/bin/niri` and the package's niri takes over
  at the next login.
- **A change no longer applies** (upstream rewrote that code): the rebase is
  undone and nothing is installed; the build you have keeps working. Redo the
  change on top of upstream, or drop it.
- **Uncommitted changes in the repo:** it stops before touching anything.

The build folder (`target/`) is kept so updates rebuild in a couple of
minutes; it grows over time. `cargo clean` frees it (the next build then
takes about ten minutes). The script reminds you past 10 GB.

### Going back to the package's niri

```sh
sudo rm /usr/local/bin/niri
```

Then log out and back in. If a build ever fails to start the session, do the
same from a text console (Ctrl+Alt+F3).

### Adding a change

One commit per change, placed *before* the fork's own commit (the one with
`FORK.md` and `niri-update`), and listed under Changes below. With the new
commit on top: `git rebase -i upstream/main`, move it up one line, save. Then
`git push --force-with-lease origin custom` and `niri-update`.

## Changes

- **Stale blur region** (`src/handlers/background_effect.rs`). niri flags a
  surface's blur region as changed when `set_blur_region` arrives, but the
  post-commit hook runs once per applied transaction. A commit queued before
  the request (e.g. waiting on a dmabuf) consumes the flag and caches the old
  region; the commit that carries the new region then finds nothing flagged,
  so the old blur stays on screen until another blur change. The hook now
  compares the region each commit actually applies with the cached one
  (in place: it allocates only when the region changed).
- **Liquid glass** (`src/render_helpers/glass.rs`, `shaders/glass.frag`, the
  glass path in `framebuffer_effect.rs`, `background_effect.rs`, `niri-config`'s
  `appearance.rs`). A layer rule's `background-effect { glass true }` draws a
  surface's blur region as glass instead of a flat blur. The rounded rects are
  recovered from the region's staircase of rows (each connected group = its
  box + the corner radius that best fits its stairs); each is a slab of glass
  with a convex squircle bezel, `h(x) = (1 - (1 - x)^4)^(1/4)` (the profile
  kube.io's Liquid Glass study finds Apple favours). Every pixel is a ray
  traced down through it by Snell's law: the flat middle shows the backdrop
  as it is, the bezel bends it so it wraps round the edge. Six wavelengths
  with their own index blend into the colour fringes (dispersion). The rim
  catches a thin line of light (the outer device pixel, fading over the next
  two), brightest on the edge facing the light, a little less opposite, half
  as bright on the edges facing neither: Apple's measured rims (top 0.94,
  bottom 0.84, ends 0.5 of a light toolbar's headroom). Fresnel only dims
  the rim a trace: in full it made a dark ring wider than Apple's whole rim.
  Bigger shapes are thicker and frostier (Apple: "more pronounced lensing
  and refraction effects, and a softer scattering of light" as glass grows).
  Tuned in the `blur` block (these are the defaults):
  ```kdl
  blur {
      glass {
          thickness 62      // px tall: how strongly the bezel bends the backdrop
          bezel 26          // px: width of the curved band along the edge
          ior 1.5           // refractive index (window glass)
          dispersion 0.06   // red / blue index offset: the colour fringes
          specular 0.21     // light on the rim (surfaces add their own on top)
          light-angle 0     // degrees clockwise from up: straight above
          frost 0.25        // blurred share for small shapes (0 = sharp)
          frost-large 1     // ... and large ones (from 60 to 240 px tall)
      }
  }
  ```
  Thickness and bezel are for a shape 100 px on its short side and scale with
  the fourth root of its size (0.5x to 1.6x; the square root left a 70 px
  dock a faint bend). Checked in a nested niri over a grid, over Apple's own
  Spotlight render, and over Apple's Golden Gate wallpaper against Apple's
  renders on it (a Liquid Glass toolbar 148 px tall: the ribbon behind its
  end folds into the same loop; the Dock's rim row by row).
  Cost: the same CPU as the blur within noise (+2 %); the extra texture reads
  are only in the bezel.
  The same commit adds a background-effect `tint` (a layer / window rule):
  ```kdl
  layer-rule {
      match namespace="^quickshell-bar$"
      background-effect {
          saturation 1.5
          tint "#5a5a5c4d"   // mixed in before the saturation; alpha = how much
      }
  }
  ```
  macOS's vibrancy saturates a menu's whole look, its veil included; a shell
  drawing its veil over niri's saturated backdrop gets the same except where
  the saturation leaves the colour range and clips (a vivid yellow's blue goes
  below 0). Mixing part of the veil in first brings it back in range, and the
  shell draws the rest (measured on a macOS 27 dark menu over a yellow row:
  162 / 124 / 44 through ours, 163 / 124 / 43 through Apple's). A rule with a
  `tint` only acts where the surface is blurred, saturation included: an
  empty region otherwise tinted and saturated the whole surface.

Foxhound (pre-release)
======================

This ZIP contains the B diagnostics snapshot. Its performance has not yet
been validated in the game. Read B-DIAGNOSTICS.md for the trace switches,
fields and limitations. Put the switches in Foxhound's "Further switches"
field. An older victory-b-q0 release is a different build.

A compatibility layer that runs one Xbox Series title on Windows.
No game files are included, and none will be: bring your own copy.

What you need
-------------
- Your own copy of the title (its folder with the .exe).
- Windows 11, 64-bit (Windows 10's Direct3D 12 lacks Shader Model 6.6; the
  program says so and stops), a DirectX 12 graphics card with current drivers.
- 32 GB of RAM and an SSD for the title's files. Keep the page file enabled.
- 12 GB of video memory for the Series X profile at 1440p. Less: choose the
  Series S profile ("1080p class").
- Only for DLSS: NVIDIA's Streamline SDK, downloaded by you from NVIDIA
  (github.com/NVIDIA-RTX/Streamline, a release .zip; its licence does not let
  it be shipped here).

Hardware of the local stable B comparison: Ryzen 7 5700X, 40 GB RAM,
RTX 5060 8 GB as the main adapter and RTX 3050 6 GB for eligible BC-texture
detiling. The game files and DirectX cache are on C: (SATA SSD); the private
VIctory cache, prepared zlib pack and logs are on G: (NVMe SSD). The route
uses Series S, 30 FPS and DLSS off. This ZIP has not yet been tested on that
route and does not contain its save or prepared pack. The launcher defaults
are different: select Series S and DLSS off for a closer comparison. The
GitHub README has the hardware and data-flow diagrams.

Start
-----
1. Unpack the .zip anywhere. Keep Foxhound.exe and victory.exe together.
2. Start Foxhound.exe. Windows may warn about an unknown publisher (the
   programs are not signed): "More info" > "Run anyway". You can build both
   programs yourself from the source instead (see the repository's README).
3. First start: choose the folder that holds your copy of the title. This is
   asked once. A shortcut "Foxhound" is put on the desktop.
4. Choose your settings and press Play.
   - First time, and after an update of Foxhound: the title's shaders are
     translated behind a loading screen (2 to 5 minutes).
   - Every time: the pipelines earlier runs asked for are compiled (seconds;
     minutes after an update of Foxhound or of the graphics driver).
   - The first time you reach a scene, its pipelines are compiled while you
     play (short hitches). They are remembered; the next start compiles them
     ahead.
5. While playing, F1 opens the settings. Each one says whether it takes
   effect "at once" or "after restart". "Controls", "Restart the game" and
   "Quit the game" are there too.

Controls
--------
A gamepad works. For keyboard and mouse, "Controls" in the launcher or the F1
menu gives every pad function two keys or mouse buttons and sets mouse look
(on/off, sensitivity, invert). Changes apply at once. Defaults: WASD move,
mouse or IJKL look, Enter or Space = A, Backspace = B, X = X, Y = Y,
Esc = Menu, Tab = View, Q/E = bumpers, right/left mouse button or Z/C =
left/right trigger, F or Shift = left stick press, H or middle button = right
stick press, arrow keys = d-pad.

Settings
--------
Resolution       1080p class = Series S profile (lightest, no DLSS);
                 1440p or 4K = Series X profile.
DLSS             Off / DLAA / Quality / Balanced / Performance. NVIDIA only,
                 needs the Streamline folder.
Frame Generation RTX 40 or later, with DLSS. Experimental.
Display          Fullscreen (borderless) / borderless window / window.
VRAM limit       The most video memory the layer plans with. Auto = what
                 Windows reports for your card.
Texture loading  All detail loaded (12 GB or more) / detail on demand.
Frame rate       The title's own 30 fps / a 60 fps target (experimental).
Process priority Normal / above normal / high.
Further switches One NAME=value a line; see the repository's README.

Where things are
----------------
Settings   %LOCALAPPDATA%\foxhound\launcher.ini
Logs       %LOCALAPPDATA%\foxhound\logs   (attach the newest to a bug report)
Caches     %LOCALAPPDATA%\victory\cache   (shaders and pipelines; safe to delete)
Saves      %LOCALAPPDATA%\victory\data
Controls   %LOCALAPPDATA%\foxhound\controls.txt

See B-DIAGNOSTICS.md and the repository's README for measurement limits.

---
layout: default
lang: en
other_lang: pl/guide.html
title: User guide
description: "How to use Millwise, step by step, with pictures: from opening a DXF drawing, an STL model or a photo to G-code for the machine."
---
{% assign img = '/img/en/' | relative_url %}

# User guide

This guide shows how to go from a drawing or a 3D model to G-code for your
machine. It describes Millwise 0.9. The program is in active development, so
some details can look a little different in newer versions.

<div class="notice"><strong>Safety first.</strong> Millwise writes programs that move a real machine. Always look at the toolpaths in the simulation and read the G-code before you run it, run new programs in the air or on scrap first, and never leave a running machine unattended.</div>

<ol class="toc">
  <li><a href="#install">Installation and first start</a></li>
  <li><a href="#window">The window</a></li>
  <li><a href="#files">Files and projects</a></li>
  <li><a href="#machine">Machine, stock and zero</a></li>
  <li><a href="#edit">Selecting and editing curves</a></li>
  <li><a href="#ops2d">2D operations</a></li>
  <li><a href="#ops3d">3D machining</a></li>
  <li><a href="#tools">Tools</a></li>
  <li><a href="#sim">Simulation</a></li>
  <li><a href="#gcode">G-code export</a></li>
  <li><a href="#control">Machine control</a></li>
  <li><a href="#keys">Keyboard and mouse</a></li>
  <li><a href="#problems">When something goes wrong</a></li>
</ol>

<h2 id="install">1. Installation and first start</h2>

On Debian, Ubuntu and derivatives the easiest way is the APT repository;
later versions then arrive with regular system updates:

```sh
curl -fsSLo /tmp/cyryllo-archive-keyring.deb https://deb.cyryllo.pl/cyryllo-archive-keyring.deb
sudo apt install /tmp/cyryllo-archive-keyring.deb
sudo apt update && sudo apt install millwise
```

Then start Millwise from the applications menu or with `millwise`.

Or download `Millwise-…-x86_64.AppImage` from the
[latest release]({{ site.repo }}/releases/latest). It is one file, there is
nothing to install:

```sh
chmod +x Millwise-*-x86_64.AppImage
./Millwise-*-x86_64.AppImage
```

You can also give a file to open: `millwise part.dxf` (or `./Millwise-*.AppImage part.dxf`).

- **Graphics.** Millwise draws with the graphics card. On NVIDIA cards, and
  when the default graphics fail, it switches to OpenGL by itself. You can
  choose yourself with `--gl` (OpenGL) or `--vulkan`.
- **Language.** Polish or English, following your system. Change it in
  **View → Język / Language**.
- **Settings** are kept in `~/.config/millwise/`: the tool library
  (`tools.json`), the machines (`machines.json`) and the program settings
  (`settings.json`). Copy this folder to move your tools and machines to
  another computer.

On the first start the tool library gets a basic set of cutters and one
example machine. Set up your own machine first (see
[Machine, stock and zero](#machine)).

<h2 id="window">2. The window</h2>

[![The main window]({{ img }}main.png)]({{ img }}main.png)

- **Tabs** at the top: **2D project** (the drawing and the operations),
  **3D model** (shown when the project has a 3D model: an STL file, a relief
  from a photo or a shape from curves) and
  **Simulation**. <kbd>Tab</kbd> switches between the 2D project and the
  simulation.
- **Toolbar** on the far left: big buttons for the groups (Select, Profile,
  Pocket, Drilling, Engraving, 3D, Zero) and, next to them, the variants of
  the chosen group.
- **Operations** next to the toolbar: the list of operations in the order of
  machining and, below it, the settings of the selected operation.
- **Right panel**: the machine, the stock, two-sided machining, the
  elements of the project (files and models), layers and curves.
- **History bar** (View → History): every change as one step; click a step
  to go back to it.
- **Status bar** at the bottom: hints for the current mode, messages and the
  cursor position.

<p><a href="{{ img }}left-panels.png"><img src="{{ img }}left-panels.png" alt="Toolbar and operations panel" style="max-height:520px"></a>
<a href="{{ img }}right-panel.png"><img src="{{ img }}right-panel.png" alt="Right panel" style="max-height:520px"></a></p>

**Mouse:** the wheel zooms, the right or middle button moves the view,
<kbd>F</kbd> fits everything on screen. Clicking an empty place in the
drawing closes the settings of the operation.

<h2 id="files">3. Files and projects</h2>

| Command | What it does |
|---|---|
| **File → Open DXF / project** (<kbd>Ctrl</kbd>+<kbd>O</kbd>) | Opens a DXF drawing, an STL model, a photo (JPG, PNG, BMP — as a relief) or a `.millwise` project as a new project. |
| **File → Add** (<kbd>Ctrl</kbd>+<kbd>I</kbd>) | Adds more files to the current project. You can pick several at once or drop files on the window. New elements are placed next to the old ones and stay selected, so you can move them right away. |
| **File → Recent files** | The last 8 files you opened, added or saved; a missing file is greyed out. **Clear the list** empties it. |
| **File → Save** (<kbd>Ctrl</kbd>+<kbd>S</kbd>) / **Save as** (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd>) | Saves everything in one `.millwise` file: the curves, the models, the operations, the stock, copies of the tools used. |
| **File → Export G-code** (<kbd>Ctrl</kbd>+<kbd>E</kbd>) | Writes the program for the machine, see [G-code export](#gcode). |

**DXF.** Lines, arcs, circles, polylines (with bulges), splines, ellipses and
blocks are read. The units come from the file; if the file does not say,
millimetres are assumed and the right panel shows the units used. The
layers of the drawing are kept: you can hide them and use them in
[automation](#automation).

**STL.** Binary and text STL files. The model gets its own tab, see
[3D machining](#ops3d).

**Photos.** JPG, PNG and BMP images become a relief, see
[Relief from a photo](#relief). A project has one 3D model: a new STL file
or photo replaces the previous one.

<h2 id="machine">4. Machine, stock and zero</h2>

### Machine

Choose the machine at the top of the right panel; **Settings…** (or
**Machines → Machines…**) opens the machines window.

[![The machines window]({{ img }}machines.png)]({{ img }}machines.png)

- **Machine type**: gantry, moving table, column or flatbed (plotter), and the
  **controller**: GRBL, FluidNC or LinuxCNC.
- **Work area**: travel in X, Y and Z, the homing corner, the longest tool
  stick-out, the safe height and the work coordinate system (G54…).
- **Motion**: maximum feeds, rapids and acceleration (used for the time
  estimate and the checks).
- **Spindle**: the type (by hand, on/off with a speed dial such as Kress,
  PWM, VFD), minimum and maximum speed and the spin-up time. For the on/off
  type the program writes a comment with the speed to set on the dial.
- **Tool change**: a pause (M0), M6, or one G-code file per tool; optionally a
  tool change position in machine coordinates (G53).
- **Equipment**: coolant (M7/M8) and a Z probe.
- **G-code** tab: file extension, decimals, G64, G2/G3 arcs or only lines,
  N line numbers, comments, your own start and end of the program.

Every operation is checked against the machine. Too deep, too fast or outside
the work area shows as a warning in the operation and before export.

### Stock

- **Thickness** of the board. **Z0 is the top of the stock.**
- **XY allowance**: the stock is the size of the drawing plus this margin on
  each side.
- **Material** (wood, MDF, aluminium, acrylic…). **To operations** copies the
  speeds and feeds for this material from the tool library to all operations.

### Program zero

The **Zero** group in the toolbar puts the XY zero in the **bottom left**
corner, the **centre** or the **top left** corner of the stock, or at a
**point** you click (it snaps to corners and circle centres). Set the same
point on the machine before you run the program.

<h2 id="edit">5. Selecting and editing curves</h2>

The **Select** group has the tools for the drawing:

| Tool | Use |
|---|---|
| **Select** | Click a curve, drag a frame for many. <kbd>Shift</kbd> or <kbd>Ctrl</kbd> + click adds to the selection. Selected curves can be dragged with the mouse. |
| **Move**, **Rotate**, **Scale** | Exact values in the panel; the change is shown live and is one step in the history. |
| **Mirror horizontally / vertically** | Right away, around the centre of the selection. |
| **Align** | Selected curves to each other: left, right, top, bottom edge or centre. |
| **Array** | Rows and columns with a gap between the copies; the copies are added to the operations of the original. |
| **Measure** | Click two points (snaps to corners and circle centres): ΔX, ΔY, distance and angle. |

**Edit** menu: undo (<kbd>Ctrl</kbd>+<kbd>Z</kbd>), redo
(<kbd>Ctrl</kbd>+<kbd>Y</kbd>), cut, copy, paste (at the mouse cursor),
delete curves (<kbd>Delete</kbd>), select all (<kbd>Ctrl</kbd>+<kbd>A</kbd>),
deselect (<kbd>Esc</kbd>). The **Curves** list in the right panel can select
all closed curves or all circles (for drilling) at once.

**Text** (in the Engraving group): type the text, choose a font and the
height of capital letters, click where to place it. The letters become curves
for engraving, pockets or V-carving.

<h2 id="ops2d">6. 2D operations</h2>

### Making an operation

1. Choose a group and a variant in the toolbar, e.g. **Profile → Outside**.
2. Click a curve. The operation is created and you can click more curves to
   add or remove them. <kbd>Enter</kbd> or <kbd>Esc</kbd> ends the mode.
3. Set the operation on the left: **tool first**, then the depth, the step
   down and the rest. The **Data: (material)** button fills the speed and
   the feeds from the tool for the material of the stock.
4. Look at the toolpath in the drawing, then in the [simulation](#sim).

Operations are machined from the top of the list. Drag them to change the
order; **Order by tool** puts the operations with the same tool together and
the cut-outs at the end. The checkbox turns an operation off without deleting
it. The panel shows the number of moves and the estimated time.

### Types

| Operation | Variants and settings |
|---|---|
| **Profile** | **Outside**, **inside** or **on line**. Climb or conventional, entry straight, by **ramp** or by **arc lead-in** (enters in the waste, leaves no mark), **stock to leave**, **finishing pass** (the last pass at full depth takes the rest off, at its own feed), **tabs** (number, width, height). |
| **Corners** | Click an inside profile or a pocket: the cutter reaches into each corner (dog-bone), so a square part fits in. |
| **Pocket** | **Offset**, **zigzag** or **adaptive** (HSM: constant cutter engagement — the cutter always takes about the step-over of material: a spiral in open areas, trochoidal loops along walls and in narrow places, never full width; starts with a helix). Curves inside become islands. Wall stock to leave and a finishing pass. |
| **Drilling** | **Single**, **peck** (retract every set depth) or **hole milling** (a helix, for holes larger than the tool). |
| **Engraving** | **On the path**, **on the left** or **on the right** of the line. |
| **V-carving** | The depth follows the width of the shape; the depth set above is the limit. Needs a V or an engraving cutter. |

<h3 id="automation">Automation</h3>

**Tools → Automation…** does several things in one step (one step in the
history, too: <kbd>Ctrl</kbd>+<kbd>Z</kbd> undoes it all):

[![The automation window]({{ img }}automation.png)]({{ img }}automation.png)

- **Operations for free curves**, layer by layer. "From the shape" decides by
  itself: a circle of a drill size is drilled (larger than the tool: hole
  milling), an outer contour gets an outside profile, a contour inside the part
  an inside profile, an open line engraving. The choices for each layer are
  remembered.
- **Corners** in all inside profiles and pockets.
- **Tabs by perimeter** on outside profiles: about one tab per 150 mm, from 2 to
  12.
- **Order by tool**, with the cut-outs at the end.

### Two-sided machining

Tick **Two-sided machining** in the right panel and choose the **flip axis**
(along X or Y, through the centre of the stock). **Add dowel holes** makes two
holes on the axis, outside the part, through the board and into the
spoilboard, as the first operation of side A. In each operation choose the
**board side**: operations of side B are mirrored and go to their own G-code
file. After flipping the board onto the dowels, set Z0 on the new top.

3D operations can be on side B too: they machine the bottom of the model,
seen from below as it lies on the flipped board — for parts shaped on both
sides. The stock should be as thick as the model (or thicker), so that the
model touches the top and the bottom of the board.

<h2 id="ops3d">7. 3D machining</h2>

### The model

Open or add an STL file. The view switches to the **3D model** tab: the
model in the stock, the toolpaths of the 3D operations and the toolbar with
only the operations that work on a model.

[![The 3D model tab]({{ img }}model3d.png)]({{ img }}model3d.png)

<p><a href="{{ img }}model-card.png"><img src="{{ img }}model-card.png" alt="Model settings in the right panel" style="max-height:560px;float:right;margin:0 0 12px 20px"></a></p>

The model card in the right panel:

- **File units** (mm or inches) and **scale**.
- **Rotate by 90°** around X, Y or Z, to put the side you want to machine on
  top.
- **Stock above the model**: the top of the model is at Z = −this value,
  the zero is in the bottom left corner of the stock. The stock thickness
  follows the model height plus this value.
- **Curves from the model**: the **silhouette** (the model seen from above)
  and the **outline above Z** (where the model is higher than a given Z)
  become curves in the 2D project, e.g. for a cut-out profile or a 2.5D
  pocket around the model.

If the model has **undercuts** (places hidden under other parts when seen
from above), a warning shows how large they are: those places cannot be
machined from the top. Turn the model or machine it from two sides.

<div style="clear:both"></div>

<h3 id="relief">Relief from a photo</h3>

[![A relief from a picture of the word CNC]({{ img }}relief.png)]({{ img }}relief.png)

Open or add a **JPG, PNG or BMP** image instead of an STL file and Millwise
turns it into a 3D model: bright places are higher, dark ones lower. The
model card then shows the photo and its settings:

- **Width (X)** — the height (Y) follows the proportions of the photo.
- **Depth** — the height difference between the darkest and the brightest
  place.
- **Base** — material left under the lowest point.
- **Smoothing** — blurs the photo, removing noise and grain; larger values
  give softer shapes.
- **Mesh spacing** — smaller gives more detail but takes longer (at most
  1000 points on the longer side).
- **Dark is higher** — for pictures in which the raised parts are dark.

Under **Image**, **Shape** and **Crop** there are filters, and the picture
in the card shows the heights after them (brighter = higher) as you change
them:

- **Black / white point** and **Auto levels** — use the full depth; **gamma**
  raises or lowers the dark places.
- **Denoise** removes specks and keeps edges, **smoothing** softens,
  **sharpen** brings out fine details.
- **Mirror** — left and right swapped, e.g. for a stamp.
- **Flat background** — everything below a threshold lies flat on the base.
- **Steps** — only a few height levels, like contour lines.
- **Oval** — only an oval in the middle, e.g. for a portrait; **frame** — a
  flat raised border of a given width and height.
- **Crop** — cut off the edges of the photo.

Changes are applied when you release the mouse or press Enter. The relief is
then machined like any model: roughing, finishing with a ball or tapered
ball cutter, cut-out. Photos with soft light and a plain background work
best; a portrait usually needs some smoothing.

### Shape from curves

[![A shape made from the curves of the sample drawing]({{ img }}shape.png)]({{ img }}shape.png)

Select closed curves in the 2D project — lettering made with the **Text**
tool, a logo from a DXF, any outline — and click **3D › Shape**. They become
a 3D model standing exactly on the curves; holes in letters stay holes. In
the model card choose the edge **profile**: flat, rounded (radius), bevel
(angle) or dome (highest in the middle of each shape), and the height, base,
margin and mesh spacing. **Recessed** sinks the shape into a flat top
instead (a bowl, recessed lettering). The model keeps a copy of the curves:
after changing them, make the shape again.

### Operations

| Operation | What it does |
|---|---|
| **Roughing** | Removes most of the material in Z levels around the model, with extra levels just above flat areas. Leaves **stock on the model** for finishing. Without curves it covers the whole stock; closed curves selected in the 2D project limit it to the inside. |
| **Finishing — Parallel** | The tool is lowered onto the model in dense points: it touches the surface without cutting into it. Best for gentle slopes and flat areas. **Pass spacing** shows the expected scallop height; **pass angle** and **second time across** (at 90°) make steep sides smoother. Best with a ball or tapered ball cutter, after roughing. |
| **Finishing — Waterline** | Around the model at constant heights, for steep walls. Flat areas are left for the parallel finishing. |
| **Finishing — Combined** | Both in one operation: waterlines where the surface is steeper than the **split angle** (45° by default), parallel passes where it is gentler, with a small overlap so no strip is left between them. |
| **Finishing — Spiral / Radial** | One continuous spiral from the centre outwards, or passes from the centre like spokes — for domes, bowls and rosettes. The centre is the middle of the model, or of the selected curves (e.g. a circle around a dome). |
| **Finishing — Constant scallop** | Passes from the edge inwards at a constant distance measured on the surface: on steep slopes they come closer together seen from above, so the scallops are the same everywhere. Vertical walls are still best done with waterlines. |
| **Finishing — Pencil** | One pass along the inner corners and valleys, where the cutter touches two surfaces at once — with a small ball cutter after finishing with a bigger one. |
| **Roughing — rest only** | Roughing again with a smaller cutter only where the bigger one (chosen in the operation) did not fit: narrow places between features. |
| **Rest only** | Finishing only where a larger tool (chosen in the operation) could not reach: narrow valleys and corners. **Rest thicker than** skips thin leftovers. |
| **Cut-out** | An outside profile along the silhouette of the model, with tabs, to cut the part out of the stock. |
| **Engraving on the surface** | The 2D **Engraving** operation with **On the model surface** ticked: lettering or a pattern from the drawing cut at a constant depth below the surface of the model — on a curved board, a dome or a relief. |

Every finishing operation can be limited to a **slope** range: e.g. 0–2°
(**Flat only**) machines just the horizontal places — handy with a flat
cutter on the floor around a relief — and 50–90° only the steep walls.

The **depth** of a 3D operation is the lowest point the tool goes to (outside
the model). 3D toolpaths are **computed in the background**: the operation
shows "computing…" and the window keeps working. G-code can be exported when
the computation is done.

<div class="notice">3D machining has not been checked on a real machine yet. Look at the whole program in the simulation and start with soft material.</div>

<h2 id="tools">8. Tools</h2>

**Tools → Tool library…** opens the library shared by all projects. Tools are
grouped by type, the smallest diameter first.

[![The tool library]({{ img }}tools.png)]({{ img }}tools.png)

| Type | Use |
|---|---|
| **Flat** | Profiles, pockets, roughing. |
| **Ball** | 3D finishing. |
| **Tapered ball** | A V-shaped body with a hemispherical tip: strong and thin, ideal for fine 3D finishing. Set by the taper angle and the ball diameter. |
| **Bull-nose** | Flat with rounded corners: roughing and finishing of flat areas. |
| **V** | Chamfers, engraving, V-carving. |
| **Engraving** | A cone with a small flat tip: engraving and V-carving. |
| **Drill** | Drilling. |

Each tool has a number (the T in G-code), the diameter, the shank, the flute
length, the number of flutes, and **cutting data** per material:
speed, feed, plunge feed, step down and step-over. The drawing in the window
shows the real shape of the tool.

**Stick-out from holder** is how far the cutter protrudes from the collet nut
once clamped (measure from the bottom of the nut to the tip). The nut itself
is set per machine in **Machines → Spindle and tools → Tool holder**: ER11,
ER16, ER20, ER25 (typical standard nut sizes), the Kress / AMB nut (530 FM,
800 FME, 800 FME-Q, 1050 FME-1) or your own diameter and height.
When an operation goes deeper below the top of the material than the cutter
sticks out (with 1 mm to spare), the operation gets a warning that the nut
may hit the material, and the simulation draws the nut above the cutter.
0 means the stick-out is not checked. Each cutter has its own stick-out. With
the **overall length** of the cutter (tip to the end of the shank) filled in,
Millwise also knows how far the cutter can stick out at most — at least
1.5 × the shank diameter (no less than 10 mm) has to stay in the collet — and
tells you when an operation needs a longer cutter.

On the first start the library gets a **basic set**: flat, ball and V cutters
and drills in 3, 4 and 6 mm, an engraving cutter and a tapered ball cutter.
Projects keep copies of the tools they use; when you open a project with
tools that are not in your library, they are added.

**Cutter for new operations** above the operation list sets the tool that new
operations get.

<h2 id="sim">9. Simulation</h2>

The **Simulation** tab (<kbd>Tab</kbd>) shows the whole program on the stock.

[![Simulation of a 2D project]({{ img }}sim2d.png)]({{ img }}sim2d.png)

- **Play** (<kbd>Space</kbd>), pause, speed, **restart**, **end**, and
  the slider to seek. Click an operation in the list to jump to its start.
- **Show**: the material, the 3D model, the toolpaths, the rapid moves (G0)
  and the tool. The tool position and the depth are shown below.
- **Side**: for two-sided projects, side A or B (B on the flipped board).
- **Rapid moves into the material** are checked for the whole program and
  listed as collisions.

There are two ways to show it:

- **Solid (CPU)** or **Solid (GPU)**: the material is removed move by move.
  2D projects always get the exact solid computed by the processor — clean,
  vertical walls. For 3D machining and very dense programs, with **View →
  Material simulation on the graphics card (GPU)** turned on (the default),
  the graphics card does it and it stays smooth for programs of any size;
  without it the processor computes the exact solid, slowly for dense 3D
  finishing.
- **Toolpaths**: the target model with the moves already made in the colour
  of their operation, the layer being cut in yellow and the moves still to
  come darker. Instant for any size. Finished operations stay visible; only
  during a 3D operation the earlier 3D ones are hidden (roughing does not
  cover finishing).

[![3D simulation on the graphics card]({{ img }}sim3d.png)]({{ img }}sim3d.png)

[![The Toolpaths view]({{ img }}paths.png)]({{ img }}paths.png)

On a weak (for example integrated) graphics card that struggles, turn the
GPU option off.

<h2 id="gcode">10. G-code export</h2>

**File → Export G-code…** (<kbd>Ctrl</kbd>+<kbd>E</kbd>) writes the program
for the chosen machine. **G-code preview** in the operation panel shows the
code before saving.

- The program uses the post-processor of the machine (GRBL / FluidNC or
  LinuxCNC) with its own start and end, units, arcs and line numbers.
- **Tool change** as set for the machine: a pause, M6, or one file per tool.
- **Two-sided projects** give one file for each side.
- Before saving, Millwise lists the warnings: operations outside the work
  area, too deep for the tool, without a toolpath or still computing.

Always check the first run in the air or on scrap.

<h2 id="control">11. Machine control (GRBL / FluidNC)</h2>

<div class="notice"><strong>Tried on a real FluidNC machine in 0.9.4.</strong> Keep the emergency stop within reach: the Stop button in Millwise stops the machine in software only.</div>

Millwise can drive a GRBL or FluidNC machine over a **USB cable** (not over
Wi-Fi). The module is off by default: turn it on in **File → Settings… →
Modules → Machine control**, and the **Control** tab appears. The buttons
are large, so it also works on a touch screen.

[![The Control tab]({{ img }}control.png)]({{ img }}control.png)

- **Connection**: choose the USB port (the list shows the device;
  „Simulated machine” works without a machine) and its speed, then
  **Connect**. One machine at a time — the active one; while it is
  connected, the active machine cannot be changed. When Linux does not let
  you open the port, Millwise shows the command that fixes it.
- **Jogging**: X/Y, diagonals and Z, steps from 0.01 to 10 mm or
  **continuous** — the machine moves while you hold the button and stops
  when you let go. Arrow keys and PgUp/PgDn work too.
- **Zero and probe**: X0, Y0, Z0, Zero XY / XYZ (with **Undo**), Go to X0
  Y0, homing, unlocking after an alarm (with its reason), **Probe Z** with a
  plate — a search at the search feed, a back-off and a second, slow touch;
  the zero is set from the contact point. The plate thickness, the max.
  search travel (cut to what is left of the Z axis), both feeds, the
  back-off and the retract are set per machine (**Spindle and tools → Z
  probe**). At a tool change in a program the probe first moves fast (G0)
  down to the plate + 10 mm + how much longer the new cutter is than the old
  one (from the stick-out from holder; without it a 20 mm allowance), so the
  slow search is short.
- **Spindle and coolant**, and feed, spindle and rapid **overrides** while
  the program runs. A spindle with its own speed dial (e.g. Kress) switched
  by a relay has only On and Off — set the type in the machine settings.
- **View** of the work area: **Top** or **3D**, with the stock, the program
  and the tool. It opens zoomed to the model; the wheel or two fingers zoom,
  dragging pans (in 3D it rotates), **To the model** and **Whole area**
  bring it back. While connected, the dashed outline is the machine's work
  area, placed from its homing corner.
- **Program** from the current project or a G-code file. **Start** asks a
  short checklist; **Hold** / **Resume** (<kbd>Space</kbd>) and **Stop**. The
  toolpath on the top view turns green as it is cut. A manual tool change
  pauses the program: change the tool, measure Z with the probe and
  continue. **Start from…** an operation or a line first restores the
  spindle and the modes; **Trace outline** moves above the material around
  the program; **Check program** lets the controller read it without moving.
  A two-sided project shows its sides as tiles with their time. **Machine**
  next to Export G-code opens this tab with the current project.
- **Macros**: your own G-code on big buttons, on the **Macros** card next to
  G-code and Console. Add and edit them in **Machines → Macros…**; each
  machine has its own. Inactive examples (park, Z up, dust extractor) are
  there to turn on and adjust. Each macro can have a button icon: one of 15
  ready ones or your own PNG / SVG image.
- **Working while it runs**: a separate process drives the machine, so you
  can prepare the next project. A strip above the other tabs shows the
  progress with Hold and Stop; **Set as next** keeps the open project ready
  for the next start. Closing the window asks whether the machine should
  finish the program.

<h2 id="keys">12. Keyboard and mouse</h2>

| Key | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open a DXF, STL, photo or project |
| <kbd>Ctrl</kbd>+<kbd>I</kbd> | Add files to the project |
| <kbd>Ctrl</kbd>+<kbd>S</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> | Save / save as |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Export G-code |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> | Undo |
| <kbd>Ctrl</kbd>+<kbd>Y</kbd>, <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd> | Redo |
| <kbd>Ctrl</kbd>+<kbd>X</kbd> / <kbd>C</kbd> / <kbd>V</kbd> | Cut / copy / paste curves |
| <kbd>Delete</kbd> | Delete selected curves, or the selected operation |
| <kbd>Ctrl</kbd>+<kbd>A</kbd> | Select all curves |
| <kbd>Esc</kbd> / <kbd>Enter</kbd> | End the current mode, deselect |
| <kbd>Tab</kbd> | 2D project ↔ simulation |
| <kbd>F</kbd> | Fit the view |
| <kbd>Space</kbd> | Play / pause the simulation |
| Wheel | Zoom |
| Right or middle button | Move the view (in 3D: the left button turns it) |
| <kbd>Shift</kbd> / <kbd>Ctrl</kbd> + click | Add to the selection |

The same list is in **Help → Keyboard shortcuts**.

<h2 id="problems">13. When something goes wrong</h2>

- **The machine does not connect** in the Control tab: close other programs
  that use the machine, then press **Connection diagnostics…** (under
  Connect) or run `millwise --diagnose`. It checks the system and the port,
  talks to the board in several ways without moving the machine, and saves a
  report to `millwise-diagnostyka-….txt` in your home folder — send it in an
  issue.
- **The window does not open** or is black: start with `--gl`. If it still
  fails, start it from a terminal and send the messages in an issue.
- **The simulation is slow**: check that **View → Material simulation on the
  graphics card (GPU)** is on, or use the **Toolpaths** view. On a weak card
  that is slower with the GPU, turn it off.
- **A 3D operation takes long**: a smaller pass spacing and a bigger model
  mean more work; the window keeps working while it computes. A slightly
  larger spacing or curves that limit the area help.
- **"No toolpath"**: the operation has no curves, the tool is too big for the
  shape, or the depth is zero.
- **Found a bug or have an idea?** Open an [issue]({{ site.repo }}/issues),
  in English or Polish, with the project file if you can.

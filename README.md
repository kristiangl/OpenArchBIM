<img width="400" alt="Logo" src="https://github.com/user-attachments/assets/a8d24118-092c-4e25-93fd-096e7065c8b0" />

# OpenArch BIM

A free, open-source building information modelling (BIM) application for architects. Windows, Mac and Linux. Built in Rust.

**Status: early development. Not ready for real project work.** Project files will change between versions until a stable file format is announced.

## Screenshots

| | |
|---|---|
| ![Floor plan with rooms, doors and strip footings](docs/screenshots/plan.png) | ![3D view, realistic style with shadows](docs/screenshots/3d.png) |
| Floor plan: layered walls, doors, rooms with areas, strip footings dashed below | 3D view in the Realistic style with shadows |
| ![South elevation](docs/screenshots/elevation.png) | ![Door schedule](docs/screenshots/schedule.png) |
| Elevation, with levels and the footings below ground | A door schedule with from and to rooms |
| ![Sheet with title block, plan, elevation and schedule](docs/screenshots/sheet.png) | ![Family editor](docs/screenshots/family-editor.png) |
| A sheet with its title block, views and a schedule | The family editor: reference planes, labelled dimensions and a door swing |

## What it does today

Modelling
- Levels and grids, with datum alignment locks and a project base point and survey point
- Layered walls with wall types, mitred and butted joins and join cleanup, wall sweeps and reveals (skirtings, dado rails, grooves) set on the wall type, plus curved walls, split walls and curtain walls (grids, panels, mullions, doors)
- Floors, roofs and ceilings drawn from sketch boundaries, with slopes, slope arrows and shape editing
- Stairs with runs and automatic landings, ramps, and railings
- Doors and windows from loadable families, with tags and mark numbering
- Structural columns, beams, beam systems and trusses, strip footings that follow their walls, pad footings (also under selected columns) and thickened slab edges
- Model lines on a level, or on a reference plane set as the work plane in an elevation or section; model text, flat or upright
- Reference planes in plans that the snaps find
- Phases, design options, groups, arrays, copy and paste, Match Type, and Move, Copy, Rotate and Mirror in plans and in 3D

Site
- Toposolids sketched or imported from survey points, shaped with points and split lines, excavated by floors and roofs, sub-divided, split and merged, with graded regions measuring cut and fill, contours and contour labels
- Property lines sketched or typed from a survey's bearings and distances, with their area and labelled segments
- Parking bays, kerbs, kerb ramps and line marking

Views and documentation
- Plan, ceiling, elevation, section, callout, drafting, legend and 3D views, with jogged sections, view ranges, depth cueing, view templates, filters, graphic display options (shadows, transparency, sketchy lines), sun path, and hide and isolate
- Permanent and temporary dimensions, spot elevations, coordinates and slopes, text notes, detail lines, insulation, filled and masking regions, symbols, a north arrow that points to true north and a scale bar
- Tags for doors, windows, rooms and areas, material tags, and keynotes from a keynote file with a keynote legend
- Legends with wall, floor, roof and family components, and images (PNG, JPEG) in views and on sheets
- Rooms and areas (with colour fills), and schedules with calculated columns, key schedules, material takeoffs, embedded schedules and cross-schedule totals
- Project Units: length, area, volume and angle formats, decimal symbol and digit grouping, followed by dimensions, tags and schedules
- Sheets with title blocks, viewports, schedules and revisions, exported to PDF and DXF; DXF and DWG drawings imported or linked into plans
- IFC4 export and IFC import

Families and the file
- A family editor: reference planes, parameters, types, formulas, lookup tables, nested families, extrusions, blends, revolves, sweeps and voids, model text and model lines, and an annotation family editor for tags, heads and title blocks
- Starter doors and windows built on Australian frames (pressed metal and timber), bundled as editable family files
- Undo and redo, autosave backups, a review-warnings list, and a single-file project format (`.oab`) with loadable family files (`.oaf`)
- Installers for Windows, Mac and Linux that update themselves from signed GitHub releases

## What is planned

- Roofs by face, dormers and roof openings
- Linked models in the app, on top of the engine already built for large masterplans
- Scope boxes and work planes on faces
- Render export
- Worksharing, structural analysis and MEP tools, once the architectural basics are in

Australian standards and metric units come first. Other regions are welcome later.

## Principles

- **Open source.** Read it, fork it, build on it.
- **Native.** A Rust core with a WebGPU viewport (WebGL2 where the webview has no WebGPU, as on Linux). No cloud round trips between you and your files.
- **Familiar.** Concepts and workflows that working architects already know, so there is little to relearn.
- **Built for big models.** Linked models and large projects are a design goal, not an afterthought.

## Is this "vibe-coded"?

Yes, AI was used to create this app. However, unlike most other vibe-coded apps, I am taking an iterative approach to development. I have been using other BIM programs for over 15 years, so I know what feels right and wrong in the app. My approach involves implementing one feature at a time and troubleshooting and bug-fixing as I go. So rather than immediately having a full app with all of the tools that only kind of works, there is a lot more time involved up-front before there is even a usable version of the app. But when we do finally launch, it will be a much more polished experience.

## Independence

OpenArch BIM is an independent project. It is not affiliated with, endorsed by or sponsored by any software vendor. All product names and trademarks belong to their owners.

OpenArch BIM is written from scratch from published documentation, open standards and the authors' own professional experience. No code, binaries or other proprietary material from any other software product has been copied, decompiled or reverse engineered.

## Repository layout

- `crates/openarch-params` - formula language, parameter dependency graph, schedules
- `crates/openarch-links` - shared definitions and cheap placements for linked models, spatial index, level-of-detail batching
- `crates/openarch-model` - elements, joins, undo and redo, geometry, display meshes, the project file
- `crates/openarch-api` - JSON command interface used by the UI
- `crates/openarch-dev` - dev server that runs the UI and the Rust core in a normal browser
- `apps/desktop` - Tauri shell with a ribbon, Properties palette, Project Browser and the 3D viewport (WebGPU or WebGL2)

## Build and run

Run the tests:

    cargo test --workspace

Run the whole app in a browser during development:

    cargo run -p openarch-dev

then open http://127.0.0.1:8765. Windows previews use the Explorer file picker; other browser preview hosts use an in-app path dialog.

Selecting a section line shows its view properties. Edit Type selects a Section Tag; Marker Type Properties edits or duplicates its head and tail symbol choices. Elevation view types similarly select an Elevation Mark. Section end grips lengthen or shorten along the current cut plane, with a perpendicular range box throughout the drag; Align and Rotate can change its angle. New projects include separate Section Head and Section Tail families, anchored where their reference planes cross. The editable source families are in `crates/openarch-model/families`. Existing project families keep their saved artwork and type choices.

Project files change format as features are added (format 43 at the time of writing). Older projects are upgraded on opening, but earlier app builds cannot open files saved by newer ones. File compatibility will settle before the first alpha.

For a key schedule, choose Schedule keys in New Schedule, select a category and name the key selector. Add instance fields or use Add Parameter for a project/shared parameter. Insert Data Row creates a key; edit its values, then assign it to elements in Properties or an ordinary schedule. Set the selector to (none) to unlock the values while keeping them.

Callouts: View > Callout draws a box in a plan, section or elevation, which makes a view of what is inside it at about five times the scale (1:100 gives 1:20). The callout view is listed with its parent's kind of view in the Project Browser. Double-click the head to open it, drag the corner grips to change what it takes in, or drag the callout view's crop region, which moves the box. Deleting the callout or its view deletes both; deleting the parent view deletes its callouts.

Wall sweeps and reveals: Edit Type > Structure Edit... > Sweeps (or Reveals). Each row is a profile (a Profiles family type, or a plain rectangle of the width and height given), its distance from the base or top, the side it runs on, and an offset out from the face. Sweeps run the length of straight walls, mitre at corners and stop at doors and windows unless Cuttable is off. Reveals cut a groove out of the wall layers. Both show in plan where the cut plane passes through them, in sections and elevations, and in 3D. Curved walls do not take sweeps yet.

Join Geometry: Modify > Join > Join Geometry, then pick two overlapping elements (walls, floors, roofs, ceilings, structural columns, beams, foundations, slab edges) in a plan, section, elevation or 3D view. The first one picked cuts the second, so in a section the second loses what lies inside the first, and where both are the same material they draw as one piece with no line between. Multiple Join keeps the first element for several picks. Switch Join Order swaps which one cuts and Unjoin removes the join. The joins show in sections so far; plans and 3D still draw both elements whole.

Section box: tick Section Box in a 3D view's Properties to cut the model back to a box, which starts round the whole model. Drag the arrows on its faces to move them in or out, or type its extents and rotation in Properties. Modify > Selection Box (BX) boxes the selected elements in the 3D view. Where the box cuts through an element the cut face is closed over. Unticking Section Box keeps the box for next time.

Fascias and gutters: Architecture > Roof > Roof: Fascia or Roof: Gutter, then pick the roof eaves in a plan. Each edge picked runs the same profile on, mitred at the corners; picking an edge again takes it off, and Esc finishes. A selected one has Add/Remove Segments to change its edges later. Size, profile and material are on the type, offsets and flips on the instance. A gutter sits outside the fascia. They show in plans, elevations, sections and 3D.

Roof by extrusion: open an elevation or section, pick Architecture > Roof > Roof by Extrusion, and sketch the top of the roof as an open chain of lines or arcs. Finish runs it into the view over the depth of the walls, with a 300 overhang at each end; Extrusion Start and Extrusion End in Properties change that. The profile keeps its heights from the Reference Level plus Level Offset (the highest level by default), so moving the level moves the roof. A selected one has Edit Profile, which reopens the profile in a view parallel to it. Fascias and gutters cannot be picked on these roofs yet.

Soffits: Architecture > Roof > Roof: Soffit, then sketch the boundary as one or more closed loops (an inner loop leaves a hole, so a strip round the eaves is an outer and an inner loop). The underside sits at Height Offset From Level (2550 by default), and a slope arrow tilts it. Soffit types are a layer assembly built up from the underside, edited in Edit Type like a ceiling's. A floor plan shows soffits dashed overhead and a reflected ceiling plan shows them from below; elevations, sections and 3D show them in Roofs: Soffits. Edit Boundary changes a placed one.

Shafts: Architecture > Opening > Shaft, then sketch the boundary as a closed loop in a plan. Symbolic Line in the sketch ribbon draws lines that show only in plan, such as the usual cross. The shaft runs from its Base Constraint and Base Offset up to a level (Top Constraint) or by Unconnected Height, and cuts every floor and ceiling in that range, including the floor on its base level. Plans show the outline and symbolic lines where the cut plane passes through the shaft; sections show the cut floors. Shafts do not cut roofs yet: a roof opening is an inner loop in Edit Footprint with Defines Slope off.

Duplicate View: View > Duplicate View (or right-click a view in the Project Browser) offers Duplicate, Duplicate with Detailing (copies the view's detail lines, regions, text, images and symbols; dimensions and tags are not copied yet) and Duplicate as Dependent. A dependent view shows its primary through its own crop region: graphics, scale, view range, template and annotations are the primary's, and changing them from a dependent changes the primary and every dependent. Its name, crop and title on sheet are its own, so a large plan can go across several sheets. Dependents sit under their primary in the Project Browser; Convert to Independent gives one copies of the settings and annotations, and deleting a primary deletes its dependents. Only plan views take dependents so far.

Scope boxes: View > Scope Box draws one in a plan with two clicks. A plan view's Scope Box parameter (Properties, Extents) crops the view to the box, and the crop follows when the box is moved, resized or rotated. A box shows in the plans of the levels its height takes in (Bottom and Top Level with offsets), drawn dashed with its name, and picks by its edges. Its visibility is the annotation category Scope Boxes. Deleting a box leaves its views cropped where it was. Grids and section views do not take scope boxes yet. Project files are now format 44.

Matchlines and view references: View > Matchline draws a matchline in a plan (click its points, Enter finishes). It shows in every plan whose level its height takes in (Bottom and Top Constraint), so in a primary plan and all its dependents, drawn heavy dash-dot, and it prints. View > View Reference places a box beside it that reads the detail and sheet number of its Target View (or its name, or both: the Label property), the way a callout head does; it starts on another part of the same plan and Properties changes it. Their visibility is the annotation categories Matchline and View References. Scope boxes no longer print. Project files are now format 45.

Stacked walls: pick a Stacked Wall type in the wall tool's Type Selector and draw as usual. The type's Edit Structure lists its walls top first, each a basic wall type with a height, an offset and a flip; one is Variable and takes the height the others leave. Picking any of its walls shows the stacked wall's Properties, and moving, copying or deleting one does the same to the whole stack. Break Up (on the Modify tab with one selected) turns its walls into walls of their own, and giving one a basic type does the same. A starter type, Brick Veneer on Block Base, is in new projects.

Purge Unused: Manage > Purge Unused lists the families, types, materials, patterns, groups, view templates and filters nothing in the project uses, all ticked. OK removes the ticked ones in one undo step. Removing a type can leave something only it used unused in turn, so running it again may find more. Each kind of wall, floor, roof and other system type always keeps at least one type.

Keyboard shortcuts: View > Keyboard Shortcuts (KS) lists every ribbon command with its shortcuts, one to five letters or digits typed in a row (WA for Wall, BX for Selection Box). Change them, export them to a file to share an office set, or import one. They are kept per user on this computer, not in the project.

Camera views: View > 3D View > Camera, then click where the eye stands in a plan and what it looks at. A perspective 3D view opens with the eye 1750 above the plan's level. Its Properties set the eye and target heights and a far clip, and orbiting the view moves the camera with it.

Rooms: Architecture > Room places a room with a click inside an enclosed area; its Modify tab panels turn Tag on Placement on or off, place rooms in every enclosed area, open Area and Volume Computations, and pick an unplaced room to place instead of a new one. Delete in a view leaves a room in the project, unplaced; Delete Row in a room schedule removes it. A room schedule's Embedded Schedule tab lists one category's elements under each room.

Tags: Annotate > Tag by Category tags the door or window you click, Tag All tags every untagged door, window or room in the view, and Place Door and Place Window tag as they place (Tag on Placement on their Modify tab). Spacebar turns a selected tag between horizontal and vertical. A tag follows its door or window when it moves.

To export schedule values to IFC, tick Enable this schedule for IFC export on its IFC Export tab (where fields can be renamed or sent to a quantity set), then tick Export schedules as property and quantity sets in Export > IFC.

Run the desktop app (needs Rust and your platform's webview libraries):

    cd apps/desktop && npm install && npm run dev

On Ubuntu or Debian the webview libraries are:

    sudo apt install libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev

Installers for Windows, Mac and Linux are built by GitHub Actions for tagged releases. Linux comes as a .deb (Ubuntu 22.04 and later, Debian 12 and later), an .rpm (Fedora and similar) and an AppImage (most other distributions: make it executable and run it). On Linux the 3D view draws with WebGL2, because the system webview (WebKitGTK) does not offer WebGPU yet. With the NVIDIA proprietary driver the app turns off WebKitGTK's DMA-BUF renderer, which otherwise leaves the window blank.

### Updates

An installed copy checks the project's latest release on GitHub when it starts, and offers to install a newer version. Help > Check for Updates asks at any time, and File > Options turns the check at start-up off. Nothing is sent but the request for the release's `latest.json`. An update is only installed after its signature has been checked against the public key built into the program, and you are asked about unsaved work first. On Linux the AppImage updates itself; a .deb or .rpm is updated by installing the newer package.

A release is made by pushing a tag: `v0.3.0` builds version 0.3.0, signs the installers and publishes them with `latest.json`. The signing key is the repository secret `TAURI_SIGNING_PRIVATE_KEY` (made once with `npx tauri signer generate`); its public half is `plugins.updater.pubkey` in `apps/desktop/src-tauri/tauri.conf.json`. A build without the key has no updates.

Mac builds are ad-hoc signed but not notarized, so a dmg downloaded in a browser is quarantined and macOS says "damaged". Fix once in Terminal, then open normally:

    xattr -dr com.apple.quarantine ~/Downloads/"OpenArch BIM_"*.dmg      # before opening the dmg
    xattr -cr "/Applications/OpenArch BIM.app"                           # after copying the app out

## Contributing

Contribution guidelines are coming before the first public release. Until then, please open an issue before sending a pull request.

## Licence

OpenArch BIM is free software under the GNU Affero General Public License v3.0 (AGPL-3.0-only). See [LICENSE](LICENSE). If you run a modified version as a network service, you must offer its source to the users of that service.

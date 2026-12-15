# Getting started with OpenArch BIM

This guide takes you from installing the program to a PDF of a small drawing set. It assumes you have used a BIM program before; the tools work the way most architects expect. For how each tool works in more detail, see [features.md](features.md).

OpenArch BIM is an early alpha. Keep copies of anything that matters, and expect project files to change format between versions (see [Project files](#project-files) below).

## Install

Download the installer for your system from the [releases page](https://github.com/kristiangl/OpenArchBIM/releases):

- **Windows:** the `.msi` or the `-setup.exe`. Windows may warn that the publisher is unknown (the installers are not code signed yet): choose More info, then Run anyway.
- **Mac:** the `.dmg`. The app is not notarized, so macOS says it is "damaged". Clear the flag once in Terminal, then open it normally:

      xattr -dr com.apple.quarantine ~/Downloads/"OpenArch BIM_"*.dmg      # before opening the dmg
      xattr -cr "/Applications/OpenArch BIM.app"                           # after copying the app out

- **Linux:** the `.deb` (Ubuntu 22.04 and later, Debian 12 and later), the `.rpm` (Fedora and similar), or the AppImage (make it executable and run it).

The program checks for a newer version when it starts and offers to install it. Help > Check for Updates asks at any time.

## The window

- **Ribbon** across the top: Architecture, Structure, Insert, Annotate, Site, View and Manage tabs. Modify appears when something is selected, with the tools for that kind of element.
- **Properties** on the left: the selected element's instance properties, or the open view's when nothing is selected. Edit Type opens the type's properties.
- **Project Browser** under Properties: views, legends, schedules, sheets and families. Double-click to open.
- **Status bar** at the bottom: what the current tool wants next. Read it when a tool is waiting for something.

Two-letter shortcuts are typed with no modifier: WA wall, DR door, WN window, LL level, GR grid, MV move, CO copy, RO rotate, MM mirror, AL align, TR trim, OF offset, DE delete. View > Keyboard Shortcuts (KS) lists them all and lets you change them.

Esc ends the current tool. Ctrl+Z and Ctrl+Y undo and redo.

## A first project

1. **New project.** File > New, Project, template Australian (metric). It opens on the Ground floor plan, with levels Ground and Level 1.
2. **Levels.** Open an elevation (Project Browser, Elevations, North) to see the levels. Select a level and change its elevation in Properties, or use Architecture > Level (LL) to add one.
3. **Walls.** Back in the Ground plan, Architecture > Wall (WA). Pick a wall type in the Type Selector at the top of Properties, then click to draw; each click starts the next wall from the end of the last. Esc stops. The options bar sets the height (up to a level or a fixed height) and the location line.
4. **Doors and windows.** Architecture > Door (DR) or Window (WN), pick a type, and click on a wall. The flip arrows on a placed door change its swing. Tags go on as you place them while Tag on Placement is on.
5. **Floor.** Architecture > Floor, then sketch the boundary (Pick Walls is quickest) and Finish on the ribbon.
6. **Roof.** Open Level 1, Architecture > Roof > Roof by Footprint, pick the walls, set the overhang and slope, and Finish. Fascias, gutters and soffits are on the same drop-down.
7. **Rooms.** Architecture > Room, then click inside each enclosed space. Rooms show their name and area; change the name in Properties.
8. **3D.** View > 3D View. Right-drag to orbit, scroll to zoom, and drag with the wheel button to pan.

## Documentation

1. **Sections and elevations.** View > Section, then click the start and end of the section line in a plan. Double-click its head to open the view. Elevations are View > Elevation.
2. **Dimensions and tags.** Annotate > Aligned dimension, then pick walls. Annotate > Tag by Category tags a door, window or room, and Tag All does the whole view.
3. **Schedules.** View > Schedules > Schedule/Quantities, pick a category (Doors, for example) and the fields.
4. **Sheets.** View > Sheet, pick a title block. Drag views and schedules from the Project Browser onto the sheet. Fill in the title block from Manage > Project Information and the sheet's Properties.
5. **PDF.** Export on the top bar. Choose the sheets, PDF (and DXF if you need it), paper and naming, and Export.

## Project files

- Save with Ctrl+S. A project is one `.oab` file; loadable families are `.oaf` files.
- The program keeps backups of each project as you save (File > Options sets how many).
- **The file format is not settled yet.** Each version opens files from earlier versions, but an earlier version cannot open a file saved by a later one. If several people share a project, keep everyone on the same version.
- Only one person should have a project open at a time. There is no worksharing yet.

## When something goes wrong

- Help > Report a Problem opens a new issue on GitHub with the version filled in. Say what you did, what you expected and what happened. You need a GitHub account.
- Help > Open Log Folder shows the program's log. Attach the latest log to the issue if the program crashed or showed an error.
- Manage > Warnings lists modelling problems the program has found (overlapping walls, rooms not enclosed and so on).

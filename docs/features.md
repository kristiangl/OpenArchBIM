# Using OpenArch BIM: tools in more detail

Start with [getting-started.md](getting-started.md). This page explains tools that need more than a click or two, in no particular order.

## Section and elevation marks

Selecting a section line shows its view properties. Edit Type selects a Section Tag; Marker Type Properties edits or duplicates its head and tail symbol choices. Elevation view types similarly select an Elevation Mark. Section end grips lengthen or shorten along the current cut plane, with a perpendicular range box throughout the drag; Align and Rotate can change its angle. New projects include separate Section Head and Section Tail families, anchored where their reference planes cross. The editable source families are in `crates/openarch-model/families`. Existing project families keep their saved artwork and type choices.

## Key schedules

For a key schedule, choose Schedule keys in New Schedule, select a category and name the key selector. Add instance fields or use Add Parameter for a project/shared parameter. Insert Data Row creates a key; edit its values, then assign it to elements in Properties or an ordinary schedule. Set the selector to (none) to unlock the values while keeping them.

## Callouts

View > Callout draws a box in a plan, section or elevation, which makes a view of what is inside it at about five times the scale (1:100 gives 1:20). The callout view is listed with its parent's kind of view in the Project Browser. Double-click the head to open it, drag the corner grips to change what it takes in, or drag the callout view's crop region, which moves the box. Deleting the callout or its view deletes both; deleting the parent view deletes its callouts.

## Wall sweeps and reveals

Edit Type > Structure Edit... > Sweeps (or Reveals). Each row is a profile (a Profiles family type, or a plain rectangle of the width and height given), its distance from the base or top, the side it runs on, and an offset out from the face. Sweeps run the length of straight walls, mitre at corners and stop at doors and windows unless Cuttable is off. Reveals cut a groove out of the wall layers. Both show in plan where the cut plane passes through them, in sections and elevations, and in 3D. Curved walls do not take sweeps yet.

## Join Geometry

Modify > Join > Join Geometry, then pick two overlapping elements (walls, floors, roofs, ceilings, structural columns, beams, foundations, slab edges) in a plan, section, elevation or 3D view. The first one picked cuts the second, so in a section the second loses what lies inside the first, and where both are the same material they draw as one piece with no line between. Multiple Join keeps the first element for several picks. Switch Join Order swaps which one cuts and Unjoin removes the join. The joins show in sections so far; plans and 3D still draw both elements whole.

## Section box

Tick Section Box in a 3D view's Properties to cut the model back to a box, which starts round the whole model. Drag the arrows on its faces to move them in or out, or type its extents and rotation in Properties. Modify > Selection Box (BX) boxes the selected elements in the 3D view. Where the box cuts through an element the cut face is closed over. Unticking Section Box keeps the box for next time.

## Fascias and gutters

Architecture > Roof > Roof: Fascia or Roof: Gutter, then pick the roof eaves in a plan. Each edge picked runs the same profile on, mitred at the corners; picking an edge again takes it off, and Esc finishes. A selected one has Add/Remove Segments to change its edges later. Size, profile and material are on the type, offsets and flips on the instance. A gutter sits outside the fascia. They show in plans, elevations, sections and 3D.

## Roof by extrusion

Open an elevation or section, pick Architecture > Roof > Roof by Extrusion, and sketch the top of the roof as an open chain of lines or arcs. Finish runs it into the view over the depth of the walls, with a 300 overhang at each end; Extrusion Start and Extrusion End in Properties change that. The profile keeps its heights from the Reference Level plus Level Offset (the highest level by default), so moving the level moves the roof. A selected one has Edit Profile, which reopens the profile in a view parallel to it. Fascias and gutters cannot be picked on these roofs yet.

## Soffits

Architecture > Roof > Roof: Soffit, then sketch the boundary as one or more closed loops (an inner loop leaves a hole, so a strip round the eaves is an outer and an inner loop). The underside sits at Height Offset From Level (2550 by default), and a slope arrow tilts it. Soffit types are a layer assembly built up from the underside, edited in Edit Type like a ceiling's. A floor plan shows soffits dashed overhead and a reflected ceiling plan shows them from below; elevations, sections and 3D show them in Roofs: Soffits. Edit Boundary changes a placed one.

## Shafts

Architecture > Opening > Shaft, then sketch the boundary as a closed loop in a plan. Symbolic Line in the sketch ribbon draws lines that show only in plan, such as the usual cross. The shaft runs from its Base Constraint and Base Offset up to a level (Top Constraint) or by Unconnected Height, and cuts every floor and ceiling in that range, including the floor on its base level. Plans show the outline and symbolic lines where the cut plane passes through the shaft; sections show the cut floors. Shafts do not cut roofs yet: a roof opening is an inner loop in Edit Footprint with Defines Slope off.

## Duplicate View

View > Duplicate View (or right-click a view in the Project Browser) offers Duplicate, Duplicate with Detailing (copies the view's detail lines, regions, text, images and symbols; dimensions and tags are not copied yet) and Duplicate as Dependent. A dependent view shows its primary through its own crop region: graphics, scale, view range, template and annotations are the primary's, and changing them from a dependent changes the primary and every dependent. Its name, crop and title on sheet are its own, so a large plan can go across several sheets. Dependents sit under their primary in the Project Browser; Convert to Independent gives one copies of the settings and annotations, and deleting a primary deletes its dependents. Only plan views take dependents so far.

## Scope boxes

View > Scope Box draws one in a plan with two clicks. A plan view's Scope Box parameter (Properties, Extents) crops the view to the box, and the crop follows when the box is moved, resized or rotated. A box shows in the plans of the levels its height takes in (Bottom and Top Level with offsets), drawn dashed with its name, and picks by its edges. Its visibility is the annotation category Scope Boxes. Deleting a box leaves its views cropped where it was. Grids and section views do not take scope boxes yet.

## Matchlines and view references

View > Matchline draws a matchline in a plan (click its points, Enter finishes). It shows in every plan whose level its height takes in (Bottom and Top Constraint), so in a primary plan and all its dependents, drawn heavy dash-dot, and it prints. View > View Reference places a box beside it that reads the detail and sheet number of its Target View (or its name, or both: the Label property), the way a callout head does; it starts on another part of the same plan and Properties changes it. Their visibility is the annotation categories Matchline and View References. Scope boxes no longer print.

## Stacked walls

Pick a Stacked Wall type in the wall tool's Type Selector and draw as usual. The type's Edit Structure lists its walls top first, each a basic wall type with a height, an offset and a flip; one is Variable and takes the height the others leave. Picking any of its walls shows the stacked wall's Properties, and moving, copying or deleting one does the same to the whole stack. Break Up (on the Modify tab with one selected) turns its walls into walls of their own, and giving one a basic type does the same. A starter type, Brick Veneer on Block Base, is in new projects.

## Purge Unused

Manage > Purge Unused lists the families, types, materials, patterns, groups, view templates and filters nothing in the project uses, all ticked. OK removes the ticked ones in one undo step. Removing a type can leave something only it used unused in turn, so running it again may find more. Each kind of wall, floor, roof and other system type always keeps at least one type.

## Keyboard shortcuts

View > Keyboard Shortcuts (KS) lists every ribbon command with its shortcuts, one to five letters or digits typed in a row (WA for Wall, BX for Selection Box). Change them, export them to a file to share an office set, or import one. They are kept per user on this computer, not in the project.

## Camera views

View > 3D View > Camera, then click where the eye stands in a plan and what it looks at. A perspective 3D view opens with the eye 1750 above the plan's level. Its Properties set the eye and target heights and a far clip, and orbiting the view moves the camera with it.

## Rooms

Architecture > Room places a room with a click inside an enclosed area; its Modify tab panels turn Tag on Placement on or off, place rooms in every enclosed area, open Area and Volume Computations, and pick an unplaced room to place instead of a new one. Delete in a view leaves a room in the project, unplaced; Delete Row in a room schedule removes it. A room schedule's Embedded Schedule tab lists one category's elements under each room.

## Tags

Annotate > Tag by Category tags the door or window you click, Tag All tags every untagged door, window or room in the view, and Place Door and Place Window tag as they place (Tag on Placement on their Modify tab). Spacebar turns a selected tag between horizontal and vertical. A tag follows its door or window when it moves.

## Schedules in IFC

To export schedule values to IFC, tick Enable this schedule for IFC export on its IFC Export tab (where fields can be renamed or sent to a quantity set), then tick Export schedules as property and quantity sets in Export > IFC.

// Data-driven ribbon. Commands are registered here once; the UI renders from this.
// `big` items get a large button, others stack as small rows (up to 3 per stack).
// Icons come from icons.js by command id (a monogram shows where there is none yet).

// ---- the Modify tab, the same in every document ---------------------------------
// The Modify tab keeps one layout: Select, Properties, Clipboard, Geometry, Controls, Modify, View,
// Measure and Create, in that order. Each button names the command its document runs for it; a document
// with no command for an item still draws the button, greyed out, so the tab never moves. `iconOnly`
// buttons keep their name in the tooltip.
const modifyItem = (label, icon, ids = null, extra = {}) => ({ label, icon, ids, ...extra });
const MODIFY_TAB = [
  { label: "Select", items: [
    modifyItem("Modify", "select", { project: "sel", family: "f-select", annotation: "a-select" }, { big: true }) ] },
  { label: "Properties", items: [
    modifyItem("Properties", "properties", { project: "props", family: "f-props", annotation: "a-props" }, { big: true }) ] },
  { label: "Clipboard", items: [
    modifyItem("Paste", "paste", { project: "paste" }, { big: true, menu: [
      modifyItem("Paste from Clipboard", "paste", { project: "paste" }),
      modifyItem("Aligned to Selected Levels", "paste", { project: "paste-levels" }),
      modifyItem("Aligned to Selected Views", "paste", { project: "paste-views" }),
      modifyItem("Aligned to Current View", "paste", { project: "paste-current" }),
      modifyItem("Aligned to Same Place", "paste", { project: "paste-same" }) ] }),
    modifyItem("Cut", "cut", { project: "clip-cut" }),
    modifyItem("Copy", "copy", { project: "clip-copy" }),
    modifyItem("Match Type", "matchType", { project: "match-type" }) ] },
  { label: "Geometry", items: [
    modifyItem("Join", "join", { project: "join-geom" }, { menu: [
      modifyItem("Join Geometry", "join", { project: "join-geom" }),
      modifyItem("Switch Join Order", "join", { project: "join-switch" }) ] }),
    modifyItem("Unjoin", "unjoin", { project: "unjoin-geom" }),
    modifyItem("Cut", "cut", null), modifyItem("Uncut", "uncut", null),
    modifyItem("Wall Joins", "wallJoins", { project: "wjoin" }), modifyItem("Paint", "paint", null) ] },
  { label: "Controls", items: [
    modifyItem("Activate", "activate", null, { big: true }) ] },
  { label: "Modify", items: [
    modifyItem("Align", "align", {"project":"al","family":"f-align","annotation":"a-align"}, { iconOnly: true, secondary: false }),
    modifyItem("Offset", "offset", {"project":"of","family":"f-of","annotation":"a-of"}, { iconOnly: true, secondary: false }),
    modifyItem("Mirror - Pick Axis", "mirror", {"project":"mi-pick","family":"f-mi-pick","annotation":"a-mi-pick"}, { iconOnly: true, secondary: false }),
    modifyItem("Mirror - Draw Axis", "mirror", {"project":"mi-draw","family":"f-mi-draw","annotation":"a-mi-draw"}, { iconOnly: true, secondary: false }),
    modifyItem("Move", "move", {"project":"mv","family":"f-mv","annotation":"a-mv"}, { iconOnly: true, secondary: false }),
    modifyItem("Copy", "copy", {"project":"cp","family":"f-cp","annotation":"a-cp"}, { iconOnly: true, secondary: false }),
    modifyItem("Rotate", "rotate", {"project":"ro","family":"f-ro","annotation":"a-ro"}, { iconOnly: true, secondary: false }),
    modifyItem("Trim/Extend to Corner", "trim", {"project":"tr","family":"f-tr","annotation":"a-tr"}, { iconOnly: true, secondary: false }),
    modifyItem("Split", "split", {"project":"sp","family":"f-sp","annotation":"a-sp"}, { iconOnly: true, secondary: true }),
    modifyItem("Split with Gap", "split", {"project":"sp-gap","family":"f-sp-gap","annotation":"a-sp-gap"}, { iconOnly: true, secondary: true }),
    modifyItem("Unpin", "unpin", {"project":"unpin","family":null,"annotation":null}, { iconOnly: true, secondary: true }),
    modifyItem("Array", "array", {"project":"ar","family":null,"annotation":null}, { iconOnly: true, secondary: true }),
    modifyItem("Scale", "scale", {"project":"sc","family":null,"annotation":null}, { iconOnly: true, secondary: true }),
    modifyItem("Pin", "pin", {"project":"pin","family":null,"annotation":null}, { iconOnly: true, secondary: true }),
    modifyItem("Trim/Extend Single", "trim", {"project":"ts","family":"f-ts","annotation":"a-ts"}, { iconOnly: true, secondary: true }),
    modifyItem("Trim/Extend Multiple", "trim", {"project":"tm","family":"f-tm","annotation":"a-tm"}, { iconOnly: true, secondary: true }),
    modifyItem("Delete", "delete", {"project":"del","family":"f-del","annotation":"a-del"}, { iconOnly: true, secondary: true }),
    modifyItem("Demolish", "demolish", {"project":"demolish","family":null,"annotation":null}, { iconOnly: true, secondary: true }) ] },
  { label: "View", items: [
    modifyItem("Hide in View", "showHidden", { project: "hide-el" }, { iconOnly: true, menu: [
      modifyItem("Hide Elements (EH)", "showHidden", { project: "hide-el" }),
      modifyItem("Hide Category (VH)", "showHidden", { project: "hide-cat" }) ] }),
    modifyItem("Override Graphics in View", "overrideGfx", { project: "override-el" }, { iconOnly: true, menu: [
      modifyItem("By Element", "overrideGfx", { project: "override-el" }),
      modifyItem("By Category", "overrideGfx", { project: "override-cat" }) ] }),
    modifyItem("Reveal Hidden Elements (RH)", "revealHidden", { project: "reveal" }, { iconOnly: true }),
    modifyItem("Selection Box (BX)", "sectionBox", { project: "sel-box" }, { iconOnly: true }),
    modifyItem("Temporary Hide/Isolate", "tempHide", { project: "temp-hide-el" }, { iconOnly: true, menu: [
      modifyItem("Isolate Category (IC)", "tempHide", { project: "temp-iso-cat" }),
      modifyItem("Hide Category (HC)", "tempHide", { project: "temp-hide-cat" }),
      modifyItem("Isolate Element (HI)", "tempHide", { project: "temp-iso-el" }),
      modifyItem("Hide Element (HH)", "tempHide", { project: "temp-hide-el" }),
      modifyItem("Reset Temporary Hide/Isolate (HR)", "tempHide", { project: "temp-reset" }),
      modifyItem("Apply Hide/Isolate to View", "tempHide", { project: "temp-apply" }) ] }) ] },
  { label: "Measure", items: [
    modifyItem("Measure", "measure", { project: "me" }, { big: true }) ] },
  { label: "Create", items: [
    modifyItem("Create Assembly", "assembly", null),
    modifyItem("Create Group", "modelGroup", { project: "gp" }),
    modifyItem("Create Similar", "createSimilar", { project: "create-similar" }, { big: true }) ] },
];

const RIBBON = {
  Architecture: [
    { label: "Build", items: [
      { id: "wall", label: "Wall", big: true }, { id: "door", label: "Door", big: true },
      { id: "window", label: "Window", big: true }, { id: "component", label: "Component", big: true },
      { id: "column", label: "Column", big: true },
      { id: "roof", label: "Roof", big: true, menu: [{ id: "roof", label: "Roof by Footprint" }, { id: "roof-extrusion", label: "Roof by Extrusion" }, { id: "roof-fascia", label: "Roof: Fascia" }, { id: "roof-gutter", label: "Roof: Gutter" }, { id: "roof-soffit", label: "Roof: Soffit" }] }, { id: "ceiling", label: "Ceiling", big: true },
      { id: "floor", label: "Floor", big: true }, { id: "curtain", label: "Curtain System", big: true },
      { id: "curtain-grid", label: "Curtain Grid", big: true },
      { id: "stair", label: "Stair", big: true }, { id: "ramp", label: "Ramp", big: true },
      { id: "railing", label: "Railing", big: true, menu: [{ id: "railing-sketch", label: "Sketch Path" }, { id: "railing-stair", label: "Place on Stair/Ramp" }] } ] },
    { label: "Circulation", items: [] },
    { label: "Opening", items: [{ id: "shaft", label: "Shaft" }, { id: "wall-opening", label: "Wall Opening" }] },
    { label: "Model", items: [
      { id: "model-line", label: "Model Line" }, { id: "model-text", label: "Model Text" }, { id: "model-group", label: "Model Group" } ] },
    { label: "Room & Area", items: [
      { id: "room", label: "Room" }, { id: "room-sep", label: "Room Separator" }, { id: "tag-room", label: "Tag Room" }, { id: "room-settings", label: "Area and Volume", menu: [{ id: "room-settings", label: "Area and Volume Computations" }, { id: "area-schemes", label: "Area Schemes" }] },
      { id: "area", label: "Area", menu: [{ id: "area", label: "Area" }, { id: "area-plan", label: "Area Plan" }] }, { id: "area-boundary", label: "Area Boundary" }, { id: "tag-area", label: "Tag Area" } ] },
    { label: "Datum", items: [
      { id: "level", label: "Level", big: true }, { id: "grid", label: "Grid", big: true } ] },
    { label: "Work Plane", items: [
      { id: "set-wp", label: "Set" }, { id: "show-wp", label: "Show" }, { id: "ref-plane", label: "Ref Plane" }, { id: "viewer", label: "Viewer" } ] },
  ],
  Structure: [
    { label: "Structure", items: [
      { id: "s-beam", label: "Beam", big: true }, { id: "s-brace", label: "Brace", big: true },
      { id: "s-column", label: "Column", big: true }, { id: "s-truss", label: "Truss", big: true }, { id: "s-bsystem", label: "Beam System", big: true } ] },
    { label: "Foundation", items: [
      { id: "s-isolated", label: "Isolated Footing", big: true }, { id: "s-strip", label: "Strip Footing", big: true },
      { id: "s-slab", label: "Slab / Edge Thickening", big: true } ] },
  ],
  Insert: [
    { label: "Link", items: [
      { id: "link-ifc", label: "Link IFC", big: true }, { id: "link-model", label: "Link Model", big: true },
      { id: "link-cad", label: "Link CAD", big: true } ] },
    { label: "Import", items: [
      { id: "import-ifc", label: "Import IFC", big: true }, { id: "import-cad", label: "Import CAD", big: true }, { id: "import-image", label: "Image", big: true } ] },
    { label: "Load from Library", items: [
      { id: "load-family", label: "Load Family", big: true } ] },
    { label: "Export", items: [
      { id: "export-ifc", label: "Export IFC", big: true } ] },
  ],
  Annotate: [
    { label: "Dimension", items: [
      { id: "dim-aligned", label: "Aligned", big: true }, { id: "dim-linear", label: "Linear" }, { id: "dim-angular", label: "Angular" },
      { id: "dim-radial", label: "Radial" }, { id: "dim-diameter", label: "Diameter" }, { id: "dim-arc", label: "Arc Length" }, { id: "dim-elev", label: "Spot Elevation" }, { id: "dim-coord", label: "Spot Coordinate" }, { id: "dim-slope", label: "Spot Slope" } ] },
    { label: "Detail", items: [
      { id: "det-line", label: "Detail Line", big: true }, { id: "det-region", label: "Region", big: true, menu: [
        { id: "det-filled", label: "Filled Region" }, { id: "det-masking", label: "Masking Region" } ] },
      { id: "det-comp", label: "Component", big: true }, { id: "det-group", label: "Detail Group", big: true }, { id: "det-insulation", label: "Insulation", big: true },
      { id: "det-revcloud", label: "Revision Cloud", big: true } ] },
    { label: "Text", items: [
      { id: "text", label: "Text", big: true }, { id: "keynote", label: "Keynote", big: true } ] },
    { label: "Tag", items: [
      { id: "tag-all", label: "Tag All", big: true }, { id: "tag-cat", label: "Tag by Category", big: true },
      { id: "tag-mat", label: "Material Tag", big: true },
      { id: "tag-propline", label: "Property Line", big: true, menu: [
        { id: "tag-propline", label: "All Segments" }, { id: "tag-propline-seg", label: "Segments" } ] }, { id: "tag-revision", label: "Revision Tag", big: true } ] },
    { label: "Color Fill", items: [
      { id: "color-legend", label: "Color Fill Legend", big: true } ] },
    { label: "Symbol", items: [
      { id: "symbol", label: "Symbol", big: true }, { id: "north", label: "North Arrow", big: true }, { id: "scale-bar", label: "Scale Bar", big: true } ] },
  ],
  Site: [
    { label: "Model Site", items: [
      { id: "topo-sketch", label: "Toposolid", big: true, menu: [{ id: "topo-sketch", label: "Create from Sketch" }, { id: "topo-import", label: "Create from Points File" }, { id: "topo-cad", label: "Create from CAD" }] },
      { id: "site-surface", label: "Sub-Divide", big: true }, { id: "grading", label: "Graded Region", big: true },
      { id: "site-component", label: "Site Component", big: true }, { id: "parking-component", label: "Parking Component", big: true },
      { id: "cutfill", label: "Cut / Fill", big: true } ] },
    { label: "Modify Site", items: [
      { id: "topo-label", label: "Label Contours", big: true }, { id: "property-line", label: "Property Line", big: true } ] },
    { label: "Traffic", items: [
      { id: "parking", label: "Parking Bay", big: true }, { id: "linemark", label: "Line Marking", big: true },
      { id: "kerb", label: "Kerb", big: true }, { id: "kerb-ramp", label: "Kerb Ramp", big: true } ] },
  ],
  View: [
    { label: "Create", items: [
      { id: "v-plan", label: "Plan Views", big: true, menu: [
        { id: "v-floorplan", label: "Floor Plan" }, { id: "v-ceilingplan", label: "Reflected Ceiling Plan" } ] }, { id: "v-3d", label: "3D View", big: true, menu: [
        { id: "v-3d", label: "Default 3D View" }, { id: "v-camera", label: "Camera" } ] },
      { id: "v-section", label: "Section", big: true }, { id: "v-callout", label: "Callout", big: true }, { id: "v-scopebox", label: "Scope Box", big: true }, { id: "v-matchline", label: "Matchline", big: true, menu: [{ id: "v-matchline", label: "Matchline" }, { id: "v-viewref", label: "View Reference" }] }, { id: "v-elev", label: "Elevation", big: true },
      { id: "v-draft", label: "Drafting View", big: true }, { id: "v-legend", label: "Legend", big: true, menu: [{ id: "v-legend", label: "Legend" }, { id: "v-keylegend", label: "Keynote Legend" }] },
      { id: "v-sched", label: "Schedules", big: true, menu: [
        { id: "v-sched-qty", label: "Schedule/Quantities" }, { id: "v-sched-mto", label: "Material Takeoff" }, { id: "v-sched-sheets", label: "Sheet List" }, { id: "v-sched-views", label: "View List" } ] }, { id: "v-sheet", label: "Sheet", big: true },
      { id: "v-dup", label: "Duplicate View", big: true, menu: [{ id: "v-dup", label: "Duplicate" }, { id: "v-dup-detail", label: "Duplicate with Detailing" }, { id: "v-dup-dep", label: "Duplicate as Dependent" }] } ] },
    { label: "Graphics", items: [
      { id: "v-vg", label: "Visibility / Graphics", big: true }, { id: "v-filters", label: "Filters", big: true },
      { id: "v-template", label: "View Templates", big: true } ] },
    { label: "Export", items: [
      { id: "export", label: "Export", big: true } ] },
    { label: "User Interface", items: [
      { id: "v-shortcuts", label: "Keyboard Shortcuts", big: true } ] },
  ],
  Manage: [
    { label: "Settings", items: [
      { id: "m-materials", label: "Materials", big: true }, { id: "m-units", label: "Project Units", big: true },
      { id: "m-params", label: "Project Parameters", big: true }, { id: "m-globals", label: "Global Parameters", big: true }, { id: "m-shared", label: "Shared Parameters", big: true },
      { id: "m-styles", label: "Object Styles", big: true }, { id: "m-phases", label: "Phasing", big: true },
      { id: "m-revisions", label: "Revisions", big: true }, { id: "m-snaps", label: "Snaps", big: true }, { id: "m-purge", label: "Purge Unused", big: true } ] },
    { label: "Additional Settings", items: [
      { id: "m-linestyles", label: "Line Styles", big: true },
      { id: "m-lineweights", label: "Line Weights", big: true }, { id: "m-linepatterns", label: "Line Patterns", big: true },
      { id: "m-fillpatterns", label: "Fill Patterns", big: true }, { id: "m-tempdim", label: "Temporary Dimensions", big: true },
      { id: "m-families", label: "Families", big: true } ] },
    { label: "Design Options", items: [
      { id: "m-options", label: "Design Options", big: true }, { id: "m-addset", label: "Add to Set", big: true },
      { id: "m-pickedit", label: "Pick to Edit", big: true } ] },
    { label: "Project", items: [
      { id: "project-info", label: "Project Information", big: true } ] },
    { label: "Inquiry", items: [
      { id: "m-warnings", label: "Warnings", big: true } ] },
  ],
  Modify: MODIFY_TAB,
};

const PROJECT_TREE = [
  { name: "Views (all)", open: true, children: [
    { name: "Floor Plans", open: true, children: [{ name: "Ground", sel: true }, { name: "Level 1" }, { name: "Site" }] },
    { name: "Ceiling Plans", children: [{ name: "Ground" }] },
    { name: "3D Views", children: [{ name: "{3D}" }] },
    { name: "Elevations", children: [{ name: "North" }, { name: "South" }, { name: "East" }, { name: "West" }] },
    { name: "Sections", children: [] },
    { name: "Drafting Views", children: [] },
    { name: "Legends", children: [] },
    { name: "Schedules / Quantities", children: [{ name: "Room Areas" }] },
    { name: "Sheets", children: [] },
  ] },
  { name: "Families", children: [{ name: "Walls" }, { name: "Doors" }, { name: "Windows" }, { name: "Structural Framing" }] },
  { name: "Groups", children: [] },
  { name: "Links", children: [] },
];

// The family editor's ribbon (the Create / Insert / Annotate / View / Manage / Modify for a family document).
// Ids start with "f-" and are run by FamModel.commands. Buttons without a command show as "not built yet".
const FAM_EDITOR_GROUP = { label: "Family Editor", items: [
  { id: "f-load", label: "Load into Project", big: true }, { id: "f-loadclose", label: "Load into Project and Close", big: true } ] };
// The ribbon of an annotation family document (a level head, an elevation mark, a section mark). Ids start with
// "a-" and are run by AnnModel.commands.
const ANN_EDITOR_GROUP = { label: "Family Editor", items: [
  { id: "a-load", label: "Load into Project", big: true }, { id: "a-loadclose", label: "Load into Project and Close", big: true } ] };
const ANN_RIBBON = {
  Create: [
    { label: "Select", items: [{ id: "a-select", label: "Modify", big: true }] },
    { label: "Properties", items: [
      { id: "a-category", label: "Family Category and Parameters", big: true }, { id: "a-types", label: "Family Types", big: true } ] },
    { label: "Detail", items: [
      { id: "a-line", label: "Line", big: true }, { id: "a-region", label: "Filled Region", big: true }, { id: "a-mask", label: "Masking Region", big: true },
      { id: "a-symbol", label: "Symbol", big: true } ] },
    { label: "Text", items: [{ id: "a-label", label: "Label", big: true }, { id: "a-text", label: "Text", big: true }] },
    { label: "Datum", items: [{ id: "a-refline", label: "Reference Line", big: true }] },
  ],
  View: [
    { label: "Graphics", items: [{ id: "a-flip", label: "Preview Flipped", big: true }, { id: "a-fit", label: "Zoom to Fit", big: true }] },
  ],
  Modify: MODIFY_TAB,
};

const FAM_RIBBON = {
  Create: [
    { label: "Select", items: [{ id: "f-select", label: "Select", big: true }] },
    { label: "Properties", items: [
      { id: "f-category", label: "Family Category and Parameters", big: true }, { id: "f-types", label: "Family Types", big: true } ] },
    { label: "Forms", items: [
      { id: "f-ext", label: "Extrusion", big: true }, { id: "f-blend", label: "Blend", big: true }, { id: "f-revolve", label: "Revolve", big: true },
      { id: "f-sweep", label: "Sweep", big: true }, { id: "f-swblend", label: "Swept Blend", big: true },
      { id: "f-void-menu", label: "Void Forms", big: true, menu: [
        { id: "f-void-ext", label: "Void Extrusion" }, { id: "f-void-blend", label: "Void Blend" }, { id: "f-void-revolve", label: "Void Revolve" },
        { id: "f-void-sweep", label: "Void Sweep" }, { id: "f-void-swblend", label: "Void Swept Blend" } ] } ] },
    { label: "Model", items: [
      { id: "f-mline", label: "Model Line" }, { id: "f-comp", label: "Component" }, { id: "f-mtext", label: "Model Text" },
      { id: "f-opening", label: "Opening" }, { id: "f-mgroup", label: "Model Group" } ] },
    { label: "Control", items: [{ id: "f-control", label: "Control", big: true }] },
    { label: "Connectors", items: [{ id: "f-conn", label: "Connectors", big: true, menu: [
      { id: "f-conn-electrical", label: "Electrical Connector" }, { id: "f-conn-duct", label: "Duct Connector" }, { id: "f-conn-pipe", label: "Pipe Connector" },
      { id: "f-conn-cable_tray", label: "Cable Tray Connector" }, { id: "f-conn-conduit", label: "Conduit Connector" } ] }] },
    { label: "Datum", items: [{ id: "f-refline", label: "Reference Line", big: true }, { id: "f-plane", label: "Reference Plane", big: true }] },
    { label: "Work Plane", items: [{ id: "f-wpset", label: "Set" }, { id: "f-wpshow", label: "Show" }, { id: "f-wpviewer", label: "Viewer" }] },
  ],
  Insert: [
    { label: "Load from Library", items: [{ id: "f-loadfam", label: "Load Family", big: true }] },
    { label: "Import", items: [{ id: "f-impcad", label: "Import CAD", big: true }, { id: "f-impimg", label: "Image", big: true }] },
  ],
  Annotate: [
    { label: "Dimension", items: [{ id: "f-dim", label: "Aligned", big: true }] },
    { label: "Detail", items: [
      { id: "f-sym", label: "Symbolic Line", big: true }, { id: "f-region", label: "Filled Region", big: true },
      { id: "f-mask", label: "Masking Region", big: true }, { id: "f-text", label: "Text", big: true } ] },
  ],
  View: [
    { label: "Create", items: [{ id: "f-3d", label: "3D View", big: true }, { id: "f-sec", label: "Section", big: true }] },
    { label: "Graphics", items: [
      { id: "f-names", label: "Plane Names", big: true }, { id: "f-dims", label: "Dimensions", big: true }, { id: "f-vg", label: "Visibility / Graphics", big: true } ] },
  ],
  Manage: [
    { label: "Settings", items: [
      { id: "f-sharedparams", label: "Shared Parameters", big: true }, { id: "f-styles", label: "Object Styles", big: true }, { id: "f-materials", label: "Materials", big: true } ] },
    { label: "Lookup", items: [{ id: "f-lookup", label: "Manage Lookup Tables", big: true }] },
  ],
  Modify: MODIFY_TAB,
};

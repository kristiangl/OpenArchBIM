// The Help menu's About and Report a Problem, and the links to the user guide. In the desktop program links open
// in the system browser (the shell only opens addresses on the project's GitHub pages); in a browser, a new tab.
const Help = (() => {
  const REPO = "https://github.com/kristiangl/OpenArchBIM";
  const GUIDE = `${REPO}/blob/main/docs/getting-started.md`;
  function open(url) {
    if (Backend.isDesktop) return window.__TAURI__.core.invoke("open_link", { url }).catch((e) => setPrompt(String(e), true));
    window.open(url, "_blank", "noopener");
  }
  const link = (text, url) => { const a = el("a", { textContent: text, href: "#" }); a.onclick = (e) => { e.preventDefault(); open(url); }; return a; };
  function platform() {
    const ua = navigator.userAgent;
    return /Windows/.test(ua) ? "Windows" : /Mac OS X|Macintosh/.test(ua) ? "macOS" : /Linux/.test(ua) ? "Linux" : "unknown";
  }
  async function about() {
    const v = await Updates.version();
    const ver = v ? v.version : "development build (browser)";
    openModal("About OpenArch BIM", (body, foot, close) => {
      body.append(
        el("div", { className: "modal-msg", textContent: `OpenArch BIM ${ver}` }),
        el("div", { className: "modal-note", textContent: "An open source BIM authoring program. Australian standards and metric units by default." }),
        el("div", { className: "modal-note", textContent: "This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License, version 3 only. It comes with no warranty. If you run a modified version for others over a network, you must offer them its source code." }),
        el("div", { className: "modal-note" }, [link("Source code", REPO), document.createTextNode(" · "), link("Licence (AGPL-3.0)", `${REPO}/blob/main/LICENSE`), document.createTextNode(" · "), link("User guide", GUIDE)]),
      );
      foot.append(button("Close", close, true));
    });
  }
  // a new GitHub issue with the version and platform filled in; nothing is sent until the user submits it there
  async function report() {
    const v = await Updates.version();
    const body = [
      "**What happened**", "", "", "**What you expected**", "", "", "**Steps to reproduce**", "1. ", "",
      "**Details**", `- Version: ${v ? v.version : "development build (browser)"}`, `- Platform: ${platform()}`,
      "", "If the program crashed or showed an error, attach the latest log from Help > Open Log Folder.",
    ].join("\n");
    open(`${REPO}/issues/new?body=${encodeURIComponent(body)}`);
  }
  return { about, report, guide: () => open(GUIDE), open };
})();

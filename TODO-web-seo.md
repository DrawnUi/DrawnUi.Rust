# Web SEO pre-render + on-demand modules (branch web-seo)

Implementation first, items below are found on the way (each to be put to Nick before work).

- Virtualized lists only have their visible cells in the tree: a pre-rendered page holds only those rows.
- Links: buttons that navigate are written as <button>; a real <a href> needs the route a tap goes to.
- Per-route title/description API (now: shell title + first long text).
- Real path URLs: a route page boots with its hash; after the first navigation the URL goes back to /#/route.
- Pages behind a shell's tabs (tab routes) are written as pushed pages.
- Modules on demand (part 2), with fonts kept in the first payload.
- The pre-render draws the DESKTOP build: an app whose web UI differs (DrawnCut: recorder bar on desktop, trimmer on web) gets the wrong text. Fix idea: pre-render inside the browser build (headless Chrome) or a cfg the app picks.
- Desktop-only side effects run during the pre-render (DrawnCut registered its global hotkey).
- Routes that need arguments (CPC software-item) give a near-empty page: skip them or let the app list example arguments.
- Language versions (CPC de/fr/es pages): one pre-render per language.

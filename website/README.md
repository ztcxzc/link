# The website

Plain HTML, CSS and JavaScript modules: no build step, no packages, nothing loaded from other hosts.
Every push to `main` that changes this folder publishes it at <https://ztcxzc.github.io/link/>.

To see it on your own computer: `python -m http.server -d website`, then open <http://localhost:8000>.

| File | What it does |
|---|---|
| `index.html` | All text, and the drawings. Readable without scripts. |
| `css/site.css` | Colours, type, navigation, layout for wide, tall and low windows |
| `css/devices.css`, `css/scenes.css` | The drawn PC and tablet, and the other scenes |
| `js/scroll.js` | Turns the scroll position into a progress from 0 to 1 for each step |
| `js/scenes/` | One file per scene. Each draws the state for a given progress, and nothing else. |

A step's length is `--h` in hundredths of the window's height. `data-rest` is the moment shown to people who
asked their device for less movement.

GSAP was considered for the scrolling. Its license is not an open source one, so `js/scroll.js` does the work.

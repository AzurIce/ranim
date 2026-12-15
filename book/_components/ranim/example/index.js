const runtimes = new Map();

function resolveSiteRoot(doc) {
  const home = doc?.querySelector('link[rel="home"]')?.getAttribute("href");
  if (home) return new URL(home, doc.baseURI);
  for (const marker of ["/_notist/pkgs/", "/_notist/components/"]) {
    const idx = import.meta.url.indexOf(marker);
    if (idx !== -1) return new URL(import.meta.url.slice(0, idx + 1));
  }
  return new URL("./", doc?.baseURI ?? import.meta.url);
}

function loadRuntime(siteRootHref) {
  if (!runtimes.has(siteRootHref)) {
    const pending = Promise.all([
      import(new URL("ranim-viewport.js", siteRootHref).href),
      import(new URL("ranim-controls.js", siteRootHref).href),
    ]).catch((error) => {
      runtimes.delete(siteRootHref);
      throw error;
    });
    runtimes.set(siteRootHref, pending);
  }
  return runtimes.get(siteRootHref);
}

const styles = `
  :host {
    display: block;
    margin: 1.25em 0;
    color-scheme: inherit;
    --ranim-accent: var(--accent, #285fc5);
    --ranim-controls-background: var(--code, light-dark(#f5f7fa, #1e2229));
    --ranim-text: var(--fg, light-dark(#252933, #e3e7ef));
    --ranim-muted: var(--muted, light-dark(#616b7a, #a3adbd));
    --ranim-border: var(--line, light-dark(#e3e7ed, #303640));
    --font-family-code: var(--font-code, ui-monospace, SFMono-Regular, Consolas, monospace);
  }
  .frame {
    display: grid;
    overflow: hidden;
    border: 1px solid var(--ranim-border);
    border-radius: 8px;
    background: var(--ranim-controls-background);
  }
  .placeholder {
    display: grid;
    place-items: center;
    aspect-ratio: 16 / 9;
    padding: 16px;
    background: #333;
    color: #d4d8e0;
    font: 13px/1.6 var(--font-family-code);
    text-align: center;
  }
  .placeholder[hidden],
  .player[hidden] {
    display: none;
  }
  ranim-viewport::part(viewport) {
    border: 0;
    border-radius: 0;
  }
  ranim-controls::part(controls) {
    border: 0;
    border-top: 1px solid var(--ranim-border);
    border-radius: 0;
  }
  ranim-controls::part(timeline) {
    border: 0;
    border-radius: 0;
  }
`;

export default class RanimBookExample extends HTMLElement {
  static observedAttributes = ["notist-name", "notist-scene", "notist-timeline"];
  #revision = 0;
  #visible = false;
  #observer = null;
  #placeholder;
  #player;
  #viewport = null;
  #controls = null;

  constructor() {
    super();
    const root = this.attachShadow({ mode: "open" });
    root.innerHTML = `<style>${styles}</style>
      <div class="frame">
        <div class="placeholder" role="status">Preparing preview…</div>
        <div class="player" hidden></div>
      </div>`;
    this.#placeholder = root.querySelector(".placeholder");
    this.#player = root.querySelector(".player");
  }

  connectedCallback() {
    this.#syncPlaceholderLabel("Waiting for viewport…");
    if (this.#visible || typeof IntersectionObserver === "undefined") {
      this.#visible = true;
      this.#update();
      return;
    }
    this.#observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        this.#observer?.disconnect();
        this.#observer = null;
        this.#visible = true;
        this.#update();
      },
      { rootMargin: "300px 0px" },
    );
    this.#observer.observe(this);
  }

  disconnectedCallback() {
    this.#revision++;
    this.#observer?.disconnect();
    this.#observer = null;
  }

  attributeChangedCallback(attr) {
    if (!this.isConnected) return;
    if (!this.#visible) {
      this.#syncPlaceholderLabel("Waiting for viewport…");
      return;
    }
    if (attr === "notist-timeline" && this.#controls) {
      this.#controls.timelineExpanded = this.getAttribute("notist-timeline") === "true";
      return;
    }
    this.#update();
  }

  #label() {
    const name = (this.getAttribute("notist-name") ?? "").trim();
    const scene = (this.getAttribute("notist-scene") ?? "").trim();
    return scene ? `${name} · ${scene}` : name || "example";
  }

  #syncPlaceholderLabel(detail) {
    this.#placeholder.textContent = `[${this.#label()}] ${detail}`;
  }

  async #update() {
    const revision = ++this.#revision;
    const name = (this.getAttribute("notist-name") ?? "").trim();
    const scene = (this.getAttribute("notist-scene") ?? "").trim();
    const timeline = this.getAttribute("notist-timeline") === "true";

    if (!name) {
      this.#player.hidden = true;
      this.#placeholder.hidden = false;
      this.#placeholder.textContent = "Missing example name.";
      return;
    }

    const siteRoot = resolveSiteRoot(this.ownerDocument);
    this.#syncPlaceholderLabel("Loading runtime…");
    try {
      await loadRuntime(siteRoot.href);
    } catch (_) {
      if (!this.isConnected || revision !== this.#revision) return;
      this.#player.hidden = true;
      this.#placeholder.hidden = false;
      this.#syncPlaceholderLabel(
        "WASM preview not built — run `just book-preview` or `cargo examples build --book`",
      );
      return;
    }

    if (!this.isConnected || revision !== this.#revision) return;
    if (!this.#viewport) {
      this.#viewport = this.ownerDocument.createElement("ranim-viewport");
      this.#controls = this.ownerDocument.createElement("ranim-controls");
      this.#player.replaceChildren(this.#viewport, this.#controls);
      this.#controls.target = this.#viewport;
    }

    this.#controls.timelineExpanded = timeline;
    if (scene) this.#viewport.setAttribute("scene", scene);
    else this.#viewport.removeAttribute("scene");

    const pkgUrl = new URL(`examples/${encodeURIComponent(name)}/pkg/ranim_example.js`, siteRoot).href;
    if (this.#viewport.getAttribute("src") !== pkgUrl) {
      this.#viewport.setAttribute("src", pkgUrl);
    }

    this.#placeholder.hidden = true;
    this.#player.hidden = false;
  }
}

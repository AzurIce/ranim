const ROLES = {
  object: { label: "物体本体", short: "本体" },
  modifier: { label: "修改器", short: "修改器" },
  container: { label: "组织层", short: "组织层" },
};

const ROLE_ORDER = ["modifier", "container", "object"];

const styles = `
  :host {
    display: block;
    margin: 1.25em 0;
    color-scheme: inherit;
    --it-bg: var(--bg, light-dark(#ffffff, #15171b));
    --it-card-bg: var(--code, light-dark(#f8fafc, #1a1e25));
    --it-header-bg: light-dark(#f1f5f9, #1f242d);
    --it-fg: var(--fg, light-dark(#252933, #e3e7ef));
    --it-muted: var(--muted, light-dark(#616b7a, #9ca6b8));
    --it-border: var(--line, light-dark(#e2e8f0, #2e3440));
    --it-line: light-dark(#cbd5e1, #3b4454);
    --it-line-active: var(--accent, light-dark(#4338ca, #818cf8));
    --it-row-hover: light-dark(rgb(15 23 42 / 4%), rgb(255 255 255 / 5%));
    --it-font-ui: var(--font-ui, ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans CJK SC", sans-serif);
    --it-font-code: var(--font-code, ui-monospace, "SFMono-Regular", Consolas, "Liberation Mono", "Noto Sans Mono CJK SC", monospace);

    --role-object-fg: light-dark(#047857, #34d399);
    --role-object-bg: light-dark(rgb(16 185 129 / 10%), rgb(52 211 153 / 13%));
    --role-object-bg-strong: light-dark(rgb(16 185 129 / 18%), rgb(52 211 153 / 22%));
    --role-object-border: light-dark(rgb(5 150 105 / 28%), rgb(52 211 153 / 34%));
    --role-object-dot: light-dark(#10b981, #34d399);

    --role-modifier-fg: light-dark(#4338ca, #818cf8);
    --role-modifier-bg: light-dark(rgb(79 70 229 / 9%), rgb(129 140 248 / 14%));
    --role-modifier-bg-strong: light-dark(rgb(79 70 229 / 17%), rgb(129 140 248 / 24%));
    --role-modifier-border: light-dark(rgb(79 70 229 / 26%), rgb(129 140 248 / 36%));
    --role-modifier-dot: light-dark(#6366f1, #818cf8);

    --role-container-fg: light-dark(#b45309, #fbbf24);
    --role-container-bg: light-dark(rgb(217 119 6 / 10%), rgb(251 191 36 / 13%));
    --role-container-bg-strong: light-dark(rgb(217 119 6 / 18%), rgb(251 191 36 / 23%));
    --role-container-border: light-dark(rgb(217 119 6 / 28%), rgb(251 191 36 / 35%));
    --role-container-dot: light-dark(#f59e0b, #fbbf24);
  }

  * {
    box-sizing: border-box;
  }

  .card {
    border: 1px solid var(--it-border);
    border-radius: 10px;
    background: var(--it-card-bg);
    overflow: hidden;
    font-family: var(--it-font-ui);
    color: var(--it-fg);
  }

  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 12px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--it-border);
    background: var(--it-header-bg);
    font-size: 12px;
  }

  .toolbar-left {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    min-width: 0;
  }

  .title {
    font-weight: 650;
    color: var(--it-fg);
    letter-spacing: 0.01em;
    margin-right: 4px;
  }

  .legend {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .legend-btn {
    appearance: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 8px 2px 7px;
    border-radius: 999px;
    border: 1px solid var(--role-border, var(--it-border));
    background: var(--role-bg, transparent);
    color: var(--role-fg, var(--it-fg));
    font: 550 11.5px/1.45 var(--it-font-ui);
    cursor: pointer;
    transition: background-color 140ms ease, border-color 140ms ease, opacity 140ms ease, transform 120ms ease;
  }

  .legend-btn:hover,
  .legend-btn[aria-pressed="true"] {
    background: var(--role-bg-strong, var(--it-row-hover));
    border-color: var(--role-fg, var(--it-line-active));
  }

  .legend-btn:focus-visible,
  .action-btn:focus-visible,
  .toggle:focus-visible {
    outline: 2px solid var(--it-line-active);
    outline-offset: 2px;
  }

  .legend-dot {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: var(--role-dot, var(--it-muted));
    flex: 0 0 auto;
  }

  .toolbar-right {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin-left: auto;
  }

  .action-btn {
    appearance: none;
    padding: 2px 8px;
    border-radius: 6px;
    border: 1px solid var(--it-border);
    background: var(--it-bg);
    color: var(--it-muted);
    font: 500 11.5px/1.45 var(--it-font-ui);
    cursor: pointer;
    transition: color 140ms ease, border-color 140ms ease, background-color 140ms ease;
  }

  .action-btn:hover {
    color: var(--it-fg);
    border-color: var(--it-line-active);
  }

  .body {
    padding: 12px 14px 14px;
    overflow-x: auto;
  }

  .tree-root,
  .tree-children {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .tree-children {
    padding-left: 22px;
    margin-top: 2px;
  }

  .tree-children[hidden] {
    display: none;
  }

  .tree-node {
    position: relative;
    margin: 2px 0;
    --node-center: 15px;
  }

  /* Vertical continuation trunk for non-last siblings */
  .tree-children > .tree-node:not(:last-child)::before {
    content: "";
    position: absolute;
    left: -13px;
    top: -4px;
    bottom: -4px;
    width: 1.5px;
    background: var(--it-line);
    z-index: 0;
    transition: background-color 140ms ease;
  }

  /* Curved L-elbow connecting parent trunk to this node */
  .tree-children > .tree-node::after {
    content: "";
    position: absolute;
    left: -13px;
    top: -4px;
    width: 13px;
    height: calc(var(--node-center) + 4px);
    border-left: 1.5px solid var(--it-line);
    border-bottom: 1.5px solid var(--it-line);
    border-bottom-left-radius: 6px;
    pointer-events: none;
    z-index: 0;
    transition: border-color 140ms ease;
  }

  /* Highlight vertical trunk passing down to an active following sibling */
  .tree-children > .tree-node:has(~ .is-path)::before {
    background: var(--it-line-active);
    z-index: 1;
  }

  /* Highlight elbow leading directly into an active path node */
  .tree-children > .tree-node.is-path::after {
    border-color: var(--it-line-active);
    z-index: 2;
  }

  .node-row {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    min-height: 30px;
    padding: 4px 8px 4px 4px;
    border-radius: 7px;
    border: 1px solid transparent;
    transition: background-color 140ms ease, border-color 140ms ease, opacity 140ms ease;
  }

  .node-row:hover {
    background: var(--it-row-hover);
  }

  .marker-slot {
    width: 20px;
    height: 22px;
    flex: 0 0 20px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .toggle {
    appearance: none;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--it-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: color 140ms ease, background-color 140ms ease;
  }

  .toggle:hover {
    color: var(--it-fg);
    background: var(--it-row-hover);
  }

  .toggle svg {
    width: 12px;
    height: 12px;
    transform: rotate(90deg);
    transition: transform 140ms ease;
  }

  .tree-node.is-collapsed > .node-row .toggle svg {
    transform: rotate(0deg);
  }

  .leaf-dot {
    width: 7px;
    height: 7px;
    border-radius: 999px;
    background: var(--role-dot, var(--it-muted));
    box-shadow: 0 0 0 2px var(--role-bg, transparent);
  }

  .node-main {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 3px 8px;
    line-height: 1.5;
    font-size: 13.5px;
  }

  .node-expr {
    display: inline;
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--role-fg, var(--it-fg));
    font-weight: 550;
  }

  .node-expr code {
    font-family: var(--it-font-code);
    font-size: 12.75px;
    font-weight: 550;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--role-bg, light-dark(rgb(15 23 42 / 5%), rgb(255 255 255 / 7%)));
    border: 1px solid var(--role-border, transparent);
    color: var(--role-fg, var(--it-fg));
    overflow-wrap: anywhere;
    word-break: break-word;
    transition: background-color 140ms ease, border-color 140ms ease;
  }

  .node-note {
    font-size: 12.5px;
    color: var(--it-muted);
    overflow-wrap: anywhere;
  }

  .node-note code {
    font-family: var(--it-font-code);
    font-size: 0.92em;
    padding: 0 4px;
    border-radius: 4px;
    background: light-dark(rgb(15 23 42 / 6%), rgb(255 255 255 / 8%));
    color: var(--it-fg);
  }

  .collapsed-pill {
    display: none;
    align-items: center;
    padding: 0 6px;
    border-radius: 999px;
    border: 1px dashed var(--it-line);
    color: var(--it-muted);
    font-size: 11px;
    line-height: 1.5;
    white-space: nowrap;
  }

  .tree-node.is-collapsed > .node-row .collapsed-pill {
    display: inline-flex;
  }

  .role-chip {
    flex: 0 0 auto;
    margin-left: auto;
    align-self: flex-start;
    margin-top: 2px;
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid var(--role-border, var(--it-border));
    background: var(--role-bg, transparent);
    color: var(--role-fg, var(--it-muted));
    font-size: 11px;
    font-weight: 550;
    line-height: 1.45;
    white-space: nowrap;
    letter-spacing: 0.01em;
  }

  /* Role color tokens per node / legend button */
  [data-role="object"] {
    --role-fg: var(--role-object-fg);
    --role-bg: var(--role-object-bg);
    --role-bg-strong: var(--role-object-bg-strong);
    --role-border: var(--role-object-border);
    --role-dot: var(--role-object-dot);
  }

  [data-role="modifier"] {
    --role-fg: var(--role-modifier-fg);
    --role-bg: var(--role-modifier-bg);
    --role-bg-strong: var(--role-modifier-bg-strong);
    --role-border: var(--role-modifier-border);
    --role-dot: var(--role-modifier-dot);
  }

  [data-role="container"] {
    --role-fg: var(--role-container-fg);
    --role-bg: var(--role-container-bg);
    --role-bg-strong: var(--role-container-bg-strong);
    --role-border: var(--role-container-border);
    --role-dot: var(--role-container-dot);
  }

  /* Ancestor path highlighting when hovering/focusing a node */
  .card.has-path .node-row {
    opacity: 0.45;
  }

  .card.has-path .tree-node.is-path > .node-row {
    opacity: 1;
    background: var(--role-bg, var(--it-row-hover));
  }

  .card.has-path .tree-node.is-active > .node-row {
    opacity: 1;
    background: var(--role-bg-strong, var(--it-row-hover));
    border-color: var(--role-border, var(--it-line-active));
  }

  .card.has-path .tree-node.is-active > .node-row .node-expr code {
    background: var(--role-bg-strong, transparent);
    border-color: var(--role-fg, var(--it-line-active));
  }

  /* Role filter highlight when hovering or pinning a legend pill */
  .card.has-role-filter .node-row {
    opacity: 0.38;
  }

  .card.has-role-filter .tree-node.is-role-match > .node-row {
    opacity: 1;
    background: var(--role-bg-strong, var(--it-row-hover));
    border-color: var(--role-border, var(--it-line-active));
  }

  .empty {
    font-size: 13px;
    color: var(--it-muted);
    padding: 4px 2px;
  }

  @media (max-width: 540px) {
    .body {
      padding: 10px 10px 12px;
    }

    .tree-children {
      padding-left: 16px;
    }

    .tree-children > .tree-node:not(:last-child)::before,
    .tree-children > .tree-node::after {
      left: -10px;
    }

    .tree-children > .tree-node::after {
      width: 10px;
    }

    .role-chip {
      display: none;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    *, *::before, *::after {
      transition: none !important;
    }
  }
`;

function normalizeRole(value) {
  if (!value) return null;
  const v = value.trim().toLowerCase();
  return Object.prototype.hasOwnProperty.call(ROLES, v) ? v : null;
}

function getElementRole(el) {
  if (!el || el.nodeType !== Node.ELEMENT_NODE) return null;
  return (
    normalizeRole(el.getAttribute("notist-role")) ??
    normalizeRole(el.getAttribute("data-role"))
  );
}

function isBlankText(node) {
  return node.nodeType === Node.TEXT_NODE && !node.textContent.trim();
}

function trimLeadingWhitespace(nodes) {
  const result = [];
  let trimming = true;
  for (const node of nodes) {
    if (trimming && node.nodeType === Node.TEXT_NODE) {
      const cleaned = node.textContent.replace(/^[\s—–\-:：]+/, (m) =>
        /^[\s]+$/.test(m) ? "" : m.trimStart(),
      );
      if (!cleaned) continue;
      result.push(document.createTextNode(cleaned));
      trimming = false;
    } else {
      if (trimming && isBlankText(node)) continue;
      result.push(node.cloneNode(true));
      trimming = false;
    }
  }
  return result;
}

function extractListItem(li) {
  const childLists = [];
  const headContainers = [];

  for (const child of li.childNodes) {
    if (
      child.nodeType === Node.ELEMENT_NODE &&
      (child.tagName === "UL" || child.tagName === "OL")
    ) {
      childLists.push(child);
    } else {
      headContainers.push(child);
    }
  }

  const headNodes = [];
  for (const item of headContainers) {
    if (item.nodeType === Node.ELEMENT_NODE && item.tagName === "P") {
      for (const inner of item.childNodes) headNodes.push(inner);
    } else {
      headNodes.push(item);
    }
  }

  while (headNodes.length > 0 && isBlankText(headNodes[0])) headNodes.shift();
  while (headNodes.length > 0 && isBlankText(headNodes[headNodes.length - 1])) {
    headNodes.pop();
  }

  let role = getElementRole(li);
  let primaryNodes = [];
  let noteNodes = [];

  if (headNodes.length > 0 && headNodes[0].nodeType === Node.ELEMENT_NODE) {
    const firstEl = headNodes[0];
    const firstRole = getElementRole(firstEl);
    if (firstRole) {
      role = firstRole;
      if (firstEl.hasAttribute("notist-role")) {
        // Role badge wrapper (e.g. #modifier[`transform: Affine`]): unwrap its inner nodes
        primaryNodes = Array.from(firstEl.childNodes, (n) => n.cloneNode(true));
      } else {
        // Annotated element (e.g. @{ data-role: "modifier" }`transform: Affine`)
        const cloned = firstEl.cloneNode(true);
        cloned.removeAttribute("data-role");
        primaryNodes = [cloned];
      }
      noteNodes = trimLeadingWhitespace(headNodes.slice(1));
    } else {
      primaryNodes = headNodes.map((n) => n.cloneNode(true));
    }
  } else {
    primaryNodes = headNodes.map((n) => n.cloneNode(true));
  }

  const children = [];
  for (const list of childLists) {
    for (const child of list.children) {
      if (child.tagName === "LI") {
        children.push(extractListItem(child));
      }
    }
  }

  return { role, primaryNodes, noteNodes, children };
}

function countDescendants(node) {
  let total = 0;
  for (const child of node.children) {
    total += 1 + countDescendants(child);
  }
  return total;
}

function collectRoles(nodes, set) {
  for (const node of nodes) {
    if (node.role) set.add(node.role);
    collectRoles(node.children, set);
  }
}

export default class RanimItemTree extends HTMLElement {
  static observedAttributes = ["notist-title"];

  #card;
  #toolbar;
  #body;
  #observer = null;
  #renderScheduled = false;
  #pinnedRole = null;
  #hoverRole = null;
  #activeNode = null;
  #allCollapsed = false;

  constructor() {
    super();
    const root = this.attachShadow({ mode: "open" });
    root.innerHTML = `<style>${styles}</style><div class="card"><div class="toolbar"></div><div class="body"></div></div>`;
    this.#card = root.querySelector(".card");
    this.#toolbar = root.querySelector(".toolbar");
    this.#body = root.querySelector(".body");
  }

  connectedCallback() {
    if (this.childNodes.length > 0) {
      this.#render();
    } else {
      this.#scheduleRender();
    }
    this.#observer = new MutationObserver(() => this.#scheduleRender());
    this.#observer.observe(this, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["data-role", "notist-role"],
    });
  }

  disconnectedCallback() {
    this.#observer?.disconnect();
    this.#observer = null;
  }

  attributeChangedCallback() {
    if (this.isConnected) this.#scheduleRender();
  }

  #scheduleRender() {
    if (this.#renderScheduled) return;
    this.#renderScheduled = true;
    queueMicrotask(() => {
      this.#renderScheduled = false;
      if (this.isConnected) this.#render();
    });
  }

  #extractRoots() {
    const lists = [];
    for (const child of this.children) {
      if (child.tagName === "UL" || child.tagName === "OL") {
        lists.push(child);
      }
    }
    if (lists.length === 0) {
      const nested = this.querySelector("ul, ol");
      if (nested) lists.push(nested);
    }
    const roots = [];
    for (const list of lists) {
      for (const child of list.children) {
        if (child.tagName === "LI") {
          roots.push(extractListItem(child));
        }
      }
    }
    return roots;
  }

  #render() {
    const roots = this.#extractRoots();
    const presentRoles = new Set();
    collectRoles(roots, presentRoles);
    const hasBranches = roots.some((r) => r.children.length > 0);
    const title = (this.getAttribute("notist-title") ?? "").trim();

    this.#activeNode = null;
    this.#allCollapsed = false;
    this.#card.classList.remove("has-path", "has-role-filter");

    // Toolbar
    this.#toolbar.replaceChildren();
    const left = document.createElement("div");
    left.className = "toolbar-left";

    if (title) {
      const titleEl = document.createElement("span");
      titleEl.className = "title";
      titleEl.textContent = title;
      left.appendChild(titleEl);
    }

    const rolesToShow =
      presentRoles.size > 0
        ? ROLE_ORDER.filter((r) => presentRoles.has(r))
        : ROLE_ORDER;

    if (rolesToShow.length > 0) {
      const legend = document.createElement("div");
      legend.className = "legend";
      legend.setAttribute("role", "group");
      legend.setAttribute("aria-label", "角色图例");

      for (const roleKey of rolesToShow) {
        const meta = ROLES[roleKey];
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "legend-btn";
        btn.dataset.role = roleKey;
        btn.setAttribute("aria-pressed", String(this.#pinnedRole === roleKey));
        btn.title = `点击筛选或悬停高亮所有「${meta.label}」节点`;

        const dot = document.createElement("span");
        dot.className = "legend-dot";
        dot.setAttribute("aria-hidden", "true");
        btn.appendChild(dot);
        btn.appendChild(document.createTextNode(meta.label));

        btn.addEventListener("pointerenter", () => {
          this.#hoverRole = roleKey;
          this.#applyRoleFilter();
        });
        btn.addEventListener("pointerleave", () => {
          if (this.#hoverRole === roleKey) {
            this.#hoverRole = null;
            this.#applyRoleFilter();
          }
        });
        btn.addEventListener("click", () => {
          this.#pinnedRole = this.#pinnedRole === roleKey ? null : roleKey;
          for (const el of legend.querySelectorAll(".legend-btn")) {
            el.setAttribute(
              "aria-pressed",
              String(el.dataset.role === this.#pinnedRole),
            );
          }
          this.#applyRoleFilter();
        });

        legend.appendChild(btn);
      }
      left.appendChild(legend);
    }

    this.#toolbar.appendChild(left);

    if (hasBranches) {
      const right = document.createElement("div");
      right.className = "toolbar-right";
      const toggleAll = document.createElement("button");
      toggleAll.type = "button";
      toggleAll.className = "action-btn";
      toggleAll.textContent = "折叠子树";
      toggleAll.addEventListener("click", () => {
        this.#allCollapsed = !this.#allCollapsed;
        const branches = this.#body.querySelectorAll(".tree-node.has-children");
        for (const branch of branches) {
          // Keep the top-level root expanded when collapsing subtrees so the root stays visible
          if (branch.parentElement?.classList.contains("tree-root")) continue;
          this.#setCollapsed(branch, this.#allCollapsed);
        }
        toggleAll.textContent = this.#allCollapsed ? "展开全部" : "折叠子树";
      });
      right.appendChild(toggleAll);
      this.#toolbar.appendChild(right);
    }

    // Body
    this.#body.replaceChildren();
    if (roots.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty";
      empty.textContent = "（空类型树）";
      this.#body.appendChild(empty);
      return;
    }

    const rootList = document.createElement("ul");
    rootList.className = "tree-root";
    rootList.setAttribute("role", "tree");
    for (const node of roots) {
      rootList.appendChild(this.#buildNode(node));
    }
    this.#body.appendChild(rootList);

    if (this.#pinnedRole) {
      this.#applyRoleFilter();
    }
  }

  #buildNode(model) {
    const li = document.createElement("li");
    li.className = "tree-node";
    li.setAttribute("role", "treeitem");
    if (model.role) {
      li.dataset.role = model.role;
    }

    const hasChildren = model.children.length > 0;
    if (hasChildren) {
      li.classList.add("has-children");
      li.setAttribute("aria-expanded", "true");
    }

    const row = document.createElement("div");
    row.className = "node-row";

    const markerSlot = document.createElement("span");
    markerSlot.className = "marker-slot";

    if (hasChildren) {
      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.className = "toggle";
      toggle.setAttribute("aria-label", "折叠或展开子树");
      toggle.innerHTML =
        '<svg viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M4.25 2.5L7.75 6L4.25 9.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
      toggle.addEventListener("click", (e) => {
        e.stopPropagation();
        this.#setCollapsed(li, !li.classList.contains("is-collapsed"));
      });
      markerSlot.appendChild(toggle);
    } else {
      const dot = document.createElement("span");
      dot.className = "leaf-dot";
      dot.setAttribute("aria-hidden", "true");
      markerSlot.appendChild(dot);
    }
    row.appendChild(markerSlot);

    const main = document.createElement("div");
    main.className = "node-main";

    if (model.primaryNodes.length > 0) {
      const expr = document.createElement("span");
      expr.className = "node-expr";
      for (const n of model.primaryNodes) expr.appendChild(n);
      main.appendChild(expr);
    }

    if (model.noteNodes.length > 0) {
      const note = document.createElement("span");
      note.className = "node-note";
      for (const n of model.noteNodes) note.appendChild(n);
      main.appendChild(note);
    }

    if (hasChildren) {
      const count = countDescendants(model);
      const pill = document.createElement("span");
      pill.className = "collapsed-pill";
      pill.textContent = `${count} 个子节点`;
      main.appendChild(pill);
    }

    row.appendChild(main);

    if (model.role && ROLES[model.role]) {
      const chip = document.createElement("span");
      chip.className = "role-chip";
      chip.textContent = ROLES[model.role].short;
      row.appendChild(chip);
    }

    row.addEventListener("pointerenter", () => this.#setActivePath(li));
    row.addEventListener("pointerleave", () => {
      if (this.#activeNode === li) this.#setActivePath(null);
    });
    row.addEventListener("focusin", () => this.#setActivePath(li));
    row.addEventListener("focusout", (e) => {
      if (!row.contains(e.relatedTarget) && this.#activeNode === li) {
        this.#setActivePath(null);
      }
    });

    li.appendChild(row);

    if (hasChildren) {
      const ul = document.createElement("ul");
      ul.className = "tree-children";
      ul.setAttribute("role", "group");
      for (const child of model.children) {
        ul.appendChild(this.#buildNode(child));
      }
      li.appendChild(ul);
    }

    return li;
  }

  #setCollapsed(li, collapsed) {
    li.classList.toggle("is-collapsed", collapsed);
    li.setAttribute("aria-expanded", String(!collapsed));
    const ul = li.querySelector(":scope > .tree-children");
    if (ul) ul.hidden = collapsed;
  }

  #setActivePath(targetLi) {
    if (this.#activeNode === targetLi) return;
    this.#activeNode = targetLi;

    for (const el of this.#body.querySelectorAll(".is-path, .is-active")) {
      el.classList.remove("is-path", "is-active");
    }

    if (!targetLi || this.#hoverRole || this.#pinnedRole) {
      this.#card.classList.remove("has-path");
      return;
    }

    this.#card.classList.add("has-path");
    targetLi.classList.add("is-active");

    let cur = targetLi;
    while (cur && cur.classList?.contains("tree-node")) {
      cur.classList.add("is-path");
      cur = cur.parentElement?.closest(".tree-node") ?? null;
    }
  }

  #applyRoleFilter() {
    const activeRole = this.#hoverRole ?? this.#pinnedRole;
    for (const el of this.#body.querySelectorAll(".is-role-match")) {
      el.classList.remove("is-role-match");
    }

    if (!activeRole) {
      this.#card.classList.remove("has-role-filter");
      if (this.#activeNode) {
        const prev = this.#activeNode;
        this.#activeNode = null;
        this.#setActivePath(prev);
      }
      return;
    }

    this.#card.classList.remove("has-path");
    this.#card.classList.add("has-role-filter");
    for (const node of this.#body.querySelectorAll(
      `.tree-node[data-role="${activeRole}"]`,
    )) {
      node.classList.add("is-role-match");
    }
  }
}

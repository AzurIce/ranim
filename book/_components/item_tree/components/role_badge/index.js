const styles = `
  :host {
    display: inline-flex;
    align-items: baseline;
    gap: 0.36em;
    padding: 0.06em 0.52em 0.08em 0.44em;
    border-radius: 999px;
    border: 1px solid var(--rb-border);
    background: var(--rb-bg);
    color: var(--rb-fg);
    font-size: 0.9em;
    font-weight: 550;
    line-height: 1.4;
    vertical-align: 0.02em;
    white-space: nowrap;
    color-scheme: inherit;
    --rb-fg: var(--fg, light-dark(#252933, #e3e7ef));
    --rb-bg: var(--code, light-dark(#f5f7fa, #1e2229));
    --rb-border: var(--line, light-dark(#d8dee9, #363d49));
    --rb-dot: var(--muted, light-dark(#616b7a, #a3adbd));
  }

  :host([notist-role="object"]) {
    --rb-fg: light-dark(#047857, #34d399);
    --rb-bg: light-dark(rgb(16 185 129 / 10%), rgb(52 211 153 / 13%));
    --rb-border: light-dark(rgb(5 150 105 / 28%), rgb(52 211 153 / 32%));
    --rb-dot: light-dark(#10b981, #34d399);
  }

  :host([notist-role="modifier"]) {
    --rb-fg: light-dark(#4338ca, #818cf8);
    --rb-bg: light-dark(rgb(79 70 229 / 9%), rgb(129 140 248 / 14%));
    --rb-border: light-dark(rgb(79 70 229 / 26%), rgb(129 140 248 / 34%));
    --rb-dot: light-dark(#6366f1, #818cf8);
  }

  :host([notist-role="container"]) {
    --rb-fg: light-dark(#b45309, #fbbf24);
    --rb-bg: light-dark(rgb(217 119 6 / 10%), rgb(251 191 36 / 13%));
    --rb-border: light-dark(rgb(217 119 6 / 28%), rgb(251 191 36 / 34%));
    --rb-dot: light-dark(#f59e0b, #fbbf24);
  }

  .dot {
    width: 0.44em;
    height: 0.44em;
    border-radius: 999px;
    background: var(--rb-dot);
    flex: 0 0 auto;
    align-self: center;
  }

  ::slotted(code) {
    background: transparent !important;
    padding: 0 !important;
    border-radius: 0 !important;
    color: inherit !important;
    font-size: 0.94em;
    font-weight: 550;
  }

  ::slotted(strong) {
    font-weight: 650;
  }
`;

export default class RanimRoleBadge extends HTMLElement {
  static observedAttributes = ["notist-role"];

  constructor() {
    super();
    const root = this.attachShadow({ mode: "open" });
    root.innerHTML = `<style>${styles}</style><span class="dot" aria-hidden="true"></span><slot></slot>`;
  }
}

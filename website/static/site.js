import './ranim-viewport.js';
import './ranim-controls.js';

const SIDEBAR_SCROLL_KEY = 'ranim:left-sidebar-scroll';

function normalizePath(pathname) {
  return pathname.replace(/\/index\.html$/, '/');
}

function initContent(root) {
  for (const preview of root.querySelectorAll('.ranim-preview')) {
    const controls = preview.querySelector('ranim-controls');
    const viewport = preview.querySelector('ranim-viewport');
    if (controls && viewport) controls.target = viewport;
  }

  for (const heading of root.querySelectorAll('article :is(h1,h2,h3,h4,h5,h6)[id]')) {
    if (heading.querySelector('.heading-anchor')) continue;
    const anchor = document.createElement('a');
    anchor.className = 'heading-anchor';
    anchor.href = `#${encodeURIComponent(heading.id)}`;
    anchor.setAttribute('aria-label', `Anchor link for: ${heading.textContent}`);
    anchor.textContent = '⁋';
    heading.append(anchor);
  }
}

function initLeftSidebarPersistence(leftAside) {
  const sidebarNav = leftAside.querySelector('nav.outline');
  if (!sidebarNav) return;

  try {
    const saved = sessionStorage.getItem(SIDEBAR_SCROLL_KEY);
    if (saved !== null) {
      const scrollTop = Number(saved);
      if (Number.isFinite(scrollTop)) {
        sidebarNav.scrollTop = scrollTop;
      }
    } else {
      const active = sidebarNav.querySelector('.active');
      if (active) {
        const navRect = sidebarNav.getBoundingClientRect();
        const activeRect = active.getBoundingClientRect();
        if (activeRect.top < navRect.top || activeRect.bottom > navRect.bottom) {
          active.scrollIntoView({ block: 'center' });
        }
      }
    }
  } catch {
    // Ignore storage access errors (e.g., private browsing restrictions).
  }

  window.addEventListener('pagehide', () => {
    try {
      sessionStorage.setItem(SIDEBAR_SCROLL_KEY, String(sidebarNav.scrollTop));
    } catch {
      // Ignore storage write errors.
    }
  });
}

function updateLeftSidebarActive(leftAside, targetUrl, { keepScroll }) {
  const targetPath = normalizePath(targetUrl.pathname);
  for (const el of leftAside.querySelectorAll('.active')) {
    el.classList.remove('active');
  }

  let activeTarget = null;
  for (const link of leftAside.querySelectorAll('a[href]')) {
    let linkUrl;
    try {
      linkUrl = new URL(link.href, targetUrl);
    } catch {
      continue;
    }
    if (linkUrl.origin !== targetUrl.origin) continue;
    if (normalizePath(linkUrl.pathname) !== targetPath) continue;

    if (link.classList.contains('outline-group__title')) {
      const summary = link.closest('.outline-group__summary');
      if (summary) {
        summary.classList.add('active');
        activeTarget = summary;
      }
    } else {
      link.classList.add('active');
      activeTarget = link;
    }

    let details = link.closest('details');
    while (details && leftAside.contains(details)) {
      details.open = true;
      details = details.parentElement?.closest('details') ?? null;
    }
    break;
  }

  if (!keepScroll && activeTarget) {
    const sidebarNav = leftAside.querySelector('nav.outline');
    if (sidebarNav) {
      const navRect = sidebarNav.getBoundingClientRect();
      const activeRect = activeTarget.getBoundingClientRect();
      if (activeRect.top < navRect.top || activeRect.bottom > navRect.bottom) {
        activeTarget.scrollIntoView({ block: 'nearest' });
      }
    }
  }
}

function initSoftNavigation() {
  const leftAside = document.querySelector('.layout__body > aside.side.left');
  if (!leftAside || !document.querySelector('.layout__body > .content')) return;

  initLeftSidebarPersistence(leftAside);

  // Collect paths known to belong to the three-column examples section so links
  // outside it (such as Home or external docs) perform normal navigation directly.
  const sectionPaths = new Set([normalizePath(window.location.pathname)]);
  for (const link of leftAside.querySelectorAll('a[href]')) {
    try {
      const u = new URL(link.href, window.location.href);
      if (u.origin === window.location.origin) {
        sectionPaths.add(normalizePath(u.pathname));
      }
    } catch {
      // Ignore invalid URLs.
    }
  }
  const examplesPrefix = (() => {
    for (const p of sectionPaths) {
      const idx = p.indexOf('/examples/');
      if (idx !== -1) return p.slice(0, idx + '/examples/'.length);
    }
    return null;
  })();
  if (examplesPrefix) sectionPaths.add(examplesPrefix);

  function isSoftNavPath(pathname) {
    const normalized = normalizePath(pathname);
    if (sectionPaths.has(normalized)) return true;
    return examplesPrefix !== null && normalized.startsWith(examplesPrefix);
  }

  const pageCache = new Map();
  const inflightFetches = new Map();
  let navToken = 0;
  let currentKey = normalizePath(window.location.pathname) + window.location.search;

  function cacheKeyFor(url) {
    return normalizePath(url.pathname) + url.search;
  }

  async function fetchPage(url) {
    const key = cacheKeyFor(url);
    if (pageCache.has(key)) return pageCache.get(key);
    if (inflightFetches.has(key)) return inflightFetches.get(key);

    const request = fetch(url.href, {
      credentials: 'same-origin',
      headers: { 'X-Requested-With': 'ranim-soft-nav' },
    }).then(async (res) => {
      if (!res.ok) return null;
      const contentType = res.headers.get('content-type') || '';
      if (contentType && !contentType.includes('text/html')) return null;
      const html = await res.text();
      const entry = { html, finalUrl: new URL(res.url, url) };
      pageCache.set(key, entry);
      pageCache.set(cacheKeyFor(entry.finalUrl), entry);
      return entry;
    }).finally(() => {
      inflightFetches.delete(key);
    });

    inflightFetches.set(key, request);
    return request;
  }

  function prefetchLink(link) {
    if (navigator.connection?.saveData) return;
    let url;
    try {
      url = new URL(link.href, window.location.href);
    } catch {
      return;
    }
    if (url.origin !== window.location.origin) return;
    if (!isSoftNavPath(url.pathname)) return;
    const key = cacheKeyFor(url);
    if (key === currentKey || pageCache.has(key) || inflightFetches.has(key)) return;
    fetchPage(url).catch(() => {});
  }

  leftAside.addEventListener('pointerenter', (e) => {
    const link = e.target.closest?.('a[href]');
    if (link) prefetchLink(link);
  }, true);

  leftAside.addEventListener('focusin', (e) => {
    const link = e.target.closest?.('a[href]');
    if (link) prefetchLink(link);
  });

  async function navigateTo(url, { fromSidebar = false, pushState = true, restoreScrollY = null } = {}) {
    const token = ++navToken;

    const currentContent = document.querySelector('.layout__body > .content');
    const loadingTimer = window.setTimeout(() => {
      if (token === navToken) currentContent?.classList.add('is-loading');
    }, 120);

    let entry;
    try {
      entry = await fetchPage(url);
    } catch {
      window.clearTimeout(loadingTimer);
      if (token !== navToken) return;
      window.location.assign(url.href);
      return;
    }

    window.clearTimeout(loadingTimer);
    if (token !== navToken) return;
    currentContent?.classList.remove('is-loading');

    if (!entry) {
      window.location.assign(url.href);
      return;
    }

    const nextDoc = new DOMParser().parseFromString(entry.html, 'text/html');
    const nextLeft = nextDoc.querySelector('.layout__body > aside.side.left');
    const nextContent = nextDoc.querySelector('.layout__body > .content');
    const nextRight = nextDoc.querySelector('.layout__body > aside.side.right');
    if (!nextLeft || !nextContent) {
      window.location.assign(url.href);
      return;
    }

    const finalUrl = new URL(entry.finalUrl.href);
    finalUrl.hash = url.hash;

    const oldContent = document.querySelector('.layout__body > .content');
    if (oldContent) {
      for (const video of oldContent.querySelectorAll('video')) {
        video.pause();
      }
    }

    if (pushState) {
      history.replaceState({ ...history.state, scrollY: window.scrollY }, '');
      history.pushState({ scrollY: 0 }, '', finalUrl.href);
    }
    currentKey = cacheKeyFor(finalUrl);

    if (nextDoc.title) document.title = nextDoc.title;

    const importedContent = document.importNode(nextContent, true);
    oldContent?.replaceWith(importedContent);

    const oldRight = document.querySelector('.layout__body > aside.side.right');
    if (oldRight && nextRight) {
      const importedRight = document.importNode(nextRight, true);
      oldRight.replaceWith(importedRight);
      const rightNav = importedRight.querySelector('nav.outline');
      if (rightNav) rightNav.scrollTop = 0;
    }

    updateLeftSidebarActive(leftAside, finalUrl, { keepScroll: fromSidebar });
    initContent(importedContent);

    if (finalUrl.hash) {
      const targetId = decodeURIComponent(finalUrl.hash.slice(1));
      const hashTarget = document.getElementById(targetId);
      if (hashTarget) {
        hashTarget.scrollIntoView();
      } else {
        window.scrollTo(0, 0);
      }
    } else if (typeof restoreScrollY === 'number') {
      window.scrollTo(0, restoreScrollY);
    } else {
      window.scrollTo(0, 0);
    }
  }

  document.addEventListener('click', (e) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) {
      return;
    }
    const link = e.target.closest?.('a[href]');
    if (!link) return;
    if (link.hasAttribute('download') || link.hasAttribute('data-no-soft-nav')) return;
    if (link.target && link.target !== '_self') return;

    let url;
    try {
      url = new URL(link.href, window.location.href);
    } catch {
      return;
    }
    if (url.origin !== window.location.origin) return;
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return;

    const fromSidebar = leftAside.contains(link);
    if (!fromSidebar && !isSoftNavPath(url.pathname)) return;

    const nextKey = cacheKeyFor(url);
    if (nextKey === currentKey) {
      if (url.hash) return; // Allow native same-page anchor jump.
      e.preventDefault();
      window.scrollTo({ top: 0, behavior: 'smooth' });
      return;
    }

    e.preventDefault();
    navigateTo(url, { fromSidebar, pushState: true });
  });

  window.addEventListener('popstate', (e) => {
    const url = new URL(window.location.href);
    const nextKey = cacheKeyFor(url);
    if (nextKey === currentKey) return; // Hash-only change on the same page.
    if (!isSoftNavPath(url.pathname)) {
      window.location.reload();
      return;
    }
    const restoreScrollY = typeof e.state?.scrollY === 'number' ? e.state.scrollY : 0;
    navigateTo(url, { fromSidebar: false, pushState: false, restoreScrollY });
  });
}

initContent(document);
initSoftNavigation();

(() => {
  const host = window.parent;

  if (!host || host === window) return;

  const post = (message) => host.postMessage(message, "*");

  const restoreScroll = ({ x, y }) => {
    if (typeof x !== "number" || typeof y !== "number") return;

    let attempts = 0;

    const apply = () => {
      window.scrollTo(x, y);
      attempts += 1;

      if (attempts < 10 && (window.scrollX !== x || window.scrollY !== y)) {
        setTimeout(apply, 100);
      }
    };

    apply();
  };

  function reportScroll() {
    let lastX = -1;
    let lastY = -1;

    window.addEventListener(
      "scroll",
      () => {
        const x = window.scrollX;
        const y = window.scrollY;

        if (x === lastX && y === lastY) return;

        lastX = x;
        lastY = y;

        post({ type: "frammy:preview-scroll", x, y });
      },
      { passive: true, capture: true }
    );
  }

  function setupPickMode() {
    let active = false;
    let hovered;
    let frame = null;
    let pointerX = 0;
    let pointerY = 0;
    let cursorStyle = null;
    let lastSelectAt = 0;

    const rectOf = (element) => {
      if (!element) return null;

      const { left, top, width, height } = element.getBoundingClientRect();

      if (!Number.isFinite(left) || !Number.isFinite(top) || width <= 0 || height <= 0) return null;

      return { x: left, y: top, w: width, h: height };
    };

    const elementAt = (x, y) => {
      const element = document.elementFromPoint(x, y);

      if (!element || element === document.body || element === document.documentElement) return null;

      return element;
    };

    const uniqueId = (element) => {
      if (!element.id) return null;

      return document.querySelectorAll(`#${CSS.escape(element.id)}`).length === 1 ? element.id : null;
    };

    const selectorFor = (element) => {
      const ownId = uniqueId(element);
      if (ownId) return `#${CSS.escape(ownId)}`;

      const parts = [];

      for (
        let node = element;
        node && node !== document.body && node !== document.documentElement;
        node = node.parentElement
      ) {
        const nodeId = uniqueId(node);

        if (nodeId) {
          parts.unshift(`#${CSS.escape(nodeId)}`);
          break;
        }

        const classes = [...node.classList].map((name) => `.${CSS.escape(name)}`).join("");

        let index = 1;
        for (let sibling = node.previousElementSibling; sibling; sibling = sibling.previousElementSibling) {
          if (sibling.tagName === node.tagName) index += 1;
        }

        parts.unshift(`${node.tagName.toLowerCase()}${classes}:nth-of-type(${index})`);
      }

      return parts.join(" > ");
    };

    const textOf = (element) =>
      (element.innerText || element.textContent || "").replace(/\s+/g, " ").trim().slice(0, 120);

    const clearHover = () => {
      if (hovered === undefined) return;

      hovered = undefined;

      post({ type: "frammy:pick-hover", rect: null });
    };

    const reportHover = (element) => {
      if (element === hovered) return;
      if (element === null && hovered === undefined) return;

      hovered = element;

      post({ type: "frammy:pick-hover", rect: rectOf(element) });
    };

    const renderHover = () => {
      frame = null;

      if (active) reportHover(elementAt(pointerX, pointerY));
    };

    const block = (event) => {
      if (!active) return;

      event.preventDefault();
      event.stopPropagation();
      event.stopImmediatePropagation();
    };

    const selectAt = (x, y) => {
      const element = elementAt(x, y);
      if (!element) return;

      const selector = selectorFor(element);
      if (!selector) return;

      clearHover();

      post({ type: "frammy:pick-select", selector, text: textOf(element), rect: rectOf(element) });
    };

    const showCursor = (enabled) => {
      if (enabled && !cursorStyle) {
        cursorStyle = document.createElement("style");
        cursorStyle.textContent = "* { cursor: crosshair !important; }";
        (document.head || document.documentElement).appendChild(cursorStyle);
      } else if (!enabled && cursorStyle) {
        cursorStyle.remove();
        cursorStyle = null;
      }
    };

    document.addEventListener(
      "pointermove",
      (event) => {
        if (!active) return;

        pointerX = event.clientX;
        pointerY = event.clientY;

        if (frame === null) frame = requestAnimationFrame(renderHover);
      },
      { capture: true, passive: true }
    );
    document.addEventListener("pointerdown", block, true);
    document.addEventListener("mousedown", block, true);
    document.addEventListener("submit", block, true);
    document.addEventListener(
      "pointerup",
      (event) => {
        if (!active) return;

        block(event);

        lastSelectAt = Date.now();
        selectAt(event.clientX, event.clientY);
      },
      true
    );
    document.addEventListener(
      "click",
      (event) => {
        if (!active) return;

        block(event);

        if (Date.now() - lastSelectAt < 150) return;

        selectAt(event.clientX, event.clientY);
      },
      true
    );
    document.addEventListener(
      "pointerout",
      (event) => {
        if (active && !event.relatedTarget) clearHover();
      },
      true
    );
    window.addEventListener("blur", () => {
      if (active) clearHover();
    });
    window.addEventListener(
      "scroll",
      () => {
        if (active) clearHover();
      },
      { passive: true, capture: true }
    );

    return (enabled) => {
      enabled = Boolean(enabled);

      if (active === enabled) return;

      active = enabled;
      showCursor(enabled);

      if (enabled) {
        hovered = undefined;
      } else {
        clearHover();

        if (frame !== null) {
          cancelAnimationFrame(frame);
          frame = null;
        }
      }
    };
  }

  function relayCanvasEvents() {
    window.addEventListener(
      "wheel",
      (event) => {
        event.preventDefault();

        post({
          type: "frammy:canvas-wheel",
          deltaY: event.deltaY,
          deltaMode: event.deltaMode,
          ctrlKey: event.ctrlKey,
          clientX: event.clientX,
          clientY: event.clientY,
        });
      },
      { passive: false, capture: true }
    );

    let lastScale = null;

    window.addEventListener("gesturestart", (event) => {
      event.preventDefault();

      lastScale = 1;
    });
    window.addEventListener("gesturechange", (event) => {
      event.preventDefault();

      if (lastScale === null) lastScale = 1;

      const factor = event.scale / lastScale;
      lastScale = event.scale;

      post({ type: "frammy:canvas-gesture", factor, clientX: event.clientX, clientY: event.clientY });
    });
    window.addEventListener("gestureend", (event) => {
      event.preventDefault();

      lastScale = null;
    });
  }

  const setPickMode = setupPickMode();
  reportScroll();

  if (new URLSearchParams(window.location.search).has("canvas")) relayCanvasEvents();

  window.addEventListener("message", (event) => {
    const data = event.data;

    if (!data || typeof data !== "object") return;

    if (data.type === "frammy:pick-mode") {
      setPickMode(data.active);
    } else if (data.type === "frammy:preview-restore-scroll") {
      restoreScroll(data);
    }
  });
})();

// Keep vertical wheel input local to the panel under the pointer. The player,
// dialogs, and library may each have an independent scroll container.
(() => {
    const fixture = location.href === "about:blank" || location.protocol === "data:";
    if (location.origin !== "https://open.spotify.com" &&
        !(fixture && document.getElementById("scroll-fixture"))) return false;

    window.addEventListener("wheel", event => {
        if (!event.cancelable || event.defaultPrevented || event.ctrlKey || event.metaKey ||
            event.altKey || event.shiftKey || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;

        for (const panel of event.composedPath()) {
            if (!(panel instanceof HTMLElement)) continue;
            if (panel.isContentEditable || panel.matches("input, textarea, select, [role=slider]")) return;
            const limit = panel.scrollHeight - panel.clientHeight;
            if (limit <= 0) continue;
            const style = getComputedStyle(panel);
            if (panel !== document.scrollingElement && !/^(auto|scroll|overlay)$/.test(style.overflowY)) continue;
            if (event.deltaY > 0 ? panel.scrollTop >= limit - 0.5 : panel.scrollTop <= 0) {
                if (style.overscrollBehaviorY !== "auto") return;
                continue;
            }
            const scale = event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? panel.clientHeight :
                event.deltaMode === WheelEvent.DOM_DELTA_LINE ? parseFloat(style.lineHeight) || 16 : 1;
            // Leave horizontal carousel snapping and explicit navigation alone.
            if (/^(y|block|both)/.test(style.scrollSnapType)) {
                panel.style.setProperty("scroll-snap-type", "none", "important");
            }
            event.preventDefault();
            panel.scrollBy({ top: event.deltaY * scale, behavior: "instant" });
            return;
        }
    }, { passive: false });
    return true;
})()

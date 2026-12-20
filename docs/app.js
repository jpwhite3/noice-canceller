/* NoiceCanceller companion site interactive playground & utilities */
(function () {
  "use strict";

  const PRESETS = {
    natural: { cleanup: 35, boost: 10 },
    balanced: { cleanup: 65, boost: 20 },
    studio: { cleanup: 85, boost: 40 },
  };

  let appMode = "full"; // "full" | "low" | "bypass"
  let holdingAB = false;
  let cleanupPct = 65;
  let boostPct = 20;
  let prevModeBeforeHold = "full";

  // Elements
  const badge = document.getElementById("mock-badge");
  const sub = document.getElementById("mock-sub");
  const toggle = document.getElementById("mock-toggle");
  const waveCard = document.getElementById("mock-wave-card");
  const waveMeta = document.getElementById("mock-wave-meta");
  const holdLabel = document.getElementById("mock-hold-label");
  const cutPill = document.getElementById("mock-cut-pill");
  const cleanupSlider = document.getElementById("mock-cleanup");
  const boostSlider = document.getElementById("mock-boost");
  const cleanupVal = document.getElementById("mock-cleanup-val");
  const boostVal = document.getElementById("mock-boost-val");
  const customBadge = document.getElementById("mock-custom-badge");
  const footerInfo = document.getElementById("mock-footer-info");
  const miniWf = document.getElementById("mini-wf");
  const miniStatus = document.getElementById("mini-status");
  const presetButtons = Array.from(document.querySelectorAll(".preset-btn"));
  const stateButtons = Array.from(document.querySelectorAll(".state-pill"));

  function matchingPreset(c, b) {
    for (const [key, val] of Object.entries(PRESETS)) {
      if (Math.abs(c - val.cleanup) < 1 && Math.abs(b - val.boost) < 1) {
        return key;
      }
    }
    return null;
  }

  function renderUI() {
    const effective = holdingAB ? "bypass" : appMode;
    const isLow = effective === "low";
    const isBypass = effective === "bypass";

    badge.className = "mock-badge" + (isLow ? " low" : isBypass ? " bypass" : "");
    badge.innerHTML = isBypass
      ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.4" stroke-linecap="round"><path d="M5 10v4M9 7v10M13 5v14M17 8v8M4 4l16 16"/></svg>'
      : isLow
      ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.6" stroke-linecap="round"><path d="M7 10v4M12 6v12M17 10v4"/></svg>'
      : '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.3" stroke-linecap="round"><path d="M4 10v4M8 7v10M12 4v16M16 7v10M20 10v4"/></svg>';

    toggle.className = "mock-toggle" + (isLow ? " low" : isBypass ? " bypass" : "");
    waveCard.classList.toggle("holding", holdingAB);
    waveMeta.classList.toggle("holding", holdingAB);
    cutPill.className = "cut-pill" + (isLow ? " low" : isBypass ? " bypass" : "");

    const dotColor = isLow ? "blue" : isBypass ? "amber" : "green";
    const subText = holdingAB
      ? "Raw A/B Preview"
      : isBypass
      ? "Bypassed · Raw audio"
      : isLow
      ? "Low Power · On Call"
      : "Active · On Call";
    sub.innerHTML = `<span class="dot ${dotColor}"></span>${subText}`;
    holdLabel.textContent = holdingAB ? "RAW A/B PREVIEW" : "Hold for Raw A/B";
    footerInfo.textContent = isLow ? "48 kHz · ~10 ms · RNNoise" : "48 kHz · ~10 ms · Full Quality";

    cleanupSlider.value = cleanupPct;
    boostSlider.value = boostPct;
    cleanupVal.textContent = `${cleanupPct}%`;
    boostVal.textContent = `${boostPct}%`;

    const matched = matchingPreset(cleanupPct, boostPct);
    customBadge.classList.toggle("show", matched === null);
    presetButtons.forEach((btn) => {
      const sel = btn.dataset.preset === matched;
      btn.classList.toggle("selected", sel);
      btn.classList.toggle("low", sel && isLow);
    });

    stateButtons.forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.mode === appMode);
    });

    // Mini menu-bar waveform preview
    if (miniWf) {
      miniWf.className = "mini-wf" + (isLow ? " low" : isBypass ? " bypass" : "");
      const barCount = isLow ? 3 : 5;
      miniWf.innerHTML = Array.from({ length: barCount }, () => "<span></span>").join("");
    }
    if (miniStatus) {
      miniStatus.textContent = isBypass
        ? "Bypassed"
        : isLow
        ? "Low Power (3 bars)"
        : "Full Quality (5 bars)";
    }
  }

  stateButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      appMode = btn.dataset.mode;
      renderUI();
    });
  });

  if (toggle) {
    toggle.addEventListener("click", () => {
      appMode = appMode === "bypass" ? "full" : "bypass";
      renderUI();
    });
  }

  presetButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      const p = PRESETS[btn.dataset.preset];
      if (!p) return;
      cleanupPct = p.cleanup;
      boostPct = p.boost;
      if (appMode === "bypass") appMode = "full";
      renderUI();
    });
  });

  if (cleanupSlider) {
    cleanupSlider.addEventListener("input", () => {
      cleanupPct = Number(cleanupSlider.value);
      renderUI();
    });
  }

  if (boostSlider) {
    boostSlider.addEventListener("input", () => {
      boostPct = Number(boostSlider.value);
      renderUI();
    });
  }

  // Hold-for-Raw-A/B on waveform card
  function startHold(e) {
    if (e.type === "mousedown" && e.button !== 0) return;
    if (holdingAB) return;
    prevModeBeforeHold = appMode;
    holdingAB = true;
    renderUI();
  }

  function endHold() {
    if (!holdingAB) return;
    holdingAB = false;
    appMode = prevModeBeforeHold;
    renderUI();
  }

  if (waveCard) {
    waveCard.addEventListener("mousedown", startHold);
    waveCard.addEventListener("touchstart", startHold, { passive: true });
    window.addEventListener("mouseup", endHold);
    window.addEventListener("touchend", endHold);
    window.addEventListener("touchcancel", endHold);
  }

  // Live animated dual-layer Canvas waveform
  const canvas = document.getElementById("demo-waveform");
  const ctx = canvas ? canvas.getContext("2d") : null;
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let phase = 0;

  function drawRoundedRect(c, x, y, w, h, r) {
    c.beginPath();
    c.roundRect(x, y, w, h, r);
    c.fill();
  }

  function tickWave() {
    if (!ctx || !canvas) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const effective = holdingAB ? "bypass" : appMode;
    const isLow = effective === "low";
    const isBypass = effective === "bypass";
    const bars = 30;
    const gap = w / bars;
    const bw = Math.max(2.5, gap * 0.48);
    const mid = h * 0.5;
    const strength = cleanupPct / 100;

    if (!reducedMotion) phase += 0.055;

    for (let i = 0; i < bars; i++) {
      const f = i / (bars - 1);
      const bell = Math.sin(f * Math.PI);
      const rawNoise = 0.55 + 0.45 * Math.abs(Math.sin(phase * 1.4 + i * 0.72));
      const voice = 0.35 + 0.65 * Math.abs(Math.sin(phase * 0.9 + i * 0.42));

      const rawH = Math.max(4, bell * (0.48 + rawNoise * 0.48) * h * 0.9);
      const cleanFactor = isBypass ? 1.0 : Math.max(0.22, 1.0 - strength * (isLow ? 0.55 : 0.68));
      const cleanH = Math.max(
        3,
        bell * (isBypass ? rawNoise * 0.92 : voice * (0.42 + (boostPct / 100) * 0.35) * (0.65 + 0.35 * cleanFactor)) * h * 0.82
      );
      const x = i * gap + (gap - bw) * 0.5;

      // Raw noise ghost bar
      ctx.fillStyle = holdingAB ? "rgba(245, 158, 11, 0.32)" : "rgba(255, 255, 255, 0.17)";
      drawRoundedRect(ctx, x, mid - rawH * 0.5, bw, rawH, bw * 0.5);

      // Clean foreground bar
      ctx.fillStyle = isBypass
        ? "#f59e0b"
        : isLow
        ? "#3b82f6"
        : "#22c55e";
      drawRoundedRect(ctx, x, mid - cleanH * 0.5, bw, cleanH, bw * 0.5);
    }

    // Animate mini menu-bar bars in sync
    if (miniWf) {
      const spans = miniWf.querySelectorAll("span");
      spans.forEach((s, idx) => {
        const mh = isBypass
          ? 8 + (idx % 2) * 3
          : isLow
          ? 5 + Math.abs(Math.sin(phase * 0.8 + idx * 1.1)) * 7
          : 4 + Math.abs(Math.sin(phase * 1.2 + idx * 0.85)) * 11;
        s.style.height = `${mh.toFixed(1)}px`;
      });
    }

    if (cutPill) {
      if (isBypass) {
        cutPill.textContent = "0 dB";
      } else {
        const cut = Math.round(strength * (isLow ? 16 : 22) + Math.sin(phase * 0.4) * 1.5);
        cutPill.textContent = `−${Math.max(2, cut)} dB`;
      }
    }

    if (!reducedMotion) requestAnimationFrame(tickWave);
  }

  renderUI();
  tickWave();

  // Tabs
  document.querySelectorAll(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.tab;
      document.querySelectorAll(".tab-btn").forEach((b) => {
        const active = b === btn;
        b.classList.toggle("active", active);
        b.setAttribute("aria-selected", active ? "true" : "false");
      });
      document.querySelectorAll(".tab-panel").forEach((p) => p.classList.toggle("active", p.id === `tab-${target}`));
    });
  });

  // Copy helpers
  document.querySelectorAll("[data-copy]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const el = document.getElementById(btn.dataset.copy);
      if (!el) return;
      navigator.clipboard.writeText(el.textContent.trim()).then(() => {
        const orig = btn.textContent;
        btn.textContent = "Copied!";
        setTimeout(() => { btn.textContent = orig; }, 1600);
      });
    });
  });

  // Scroll reveal
  const reveals = document.querySelectorAll(".reveal");
  if ("IntersectionObserver" in window && !reducedMotion) {
    const io = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) {
            entry.target.classList.add("visible");
            io.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.14 }
    );
    reveals.forEach((el) => io.observe(el));
  } else {
    reveals.forEach((el) => el.classList.add("visible"));
  }

  // Reveal interactive Before/After audio clip once demo WAVs exist
  fetch("assets/demo-raw.wav", { method: "HEAD" })
    .then((res) => {
      if (res.ok) {
        const box = document.getElementById("audio-demo");
        const note = document.getElementById("demo-placeholder");
        if (box) {
          box.querySelectorAll("audio[data-src]").forEach((audio) => {
            audio.setAttribute("src", audio.dataset.src);
          });
          box.style.display = "grid";
        }
        if (note) note.style.display = "none";
      }
    })
    .catch(() => {});

  // Keep version & direct download button automatically synced with latest GitHub Release
  fetch("https://api.github.com/repos/jpwhite3/noice-canceller/releases/latest")
    .then((res) => (res.ok ? res.json() : null))
    .then((rel) => {
      if (!rel || !rel.tag_name) return;
      const pkg = (rel.assets || []).find((a) => a.name && a.name.endsWith(".pkg"));
      document.querySelectorAll("[data-version-badge]").forEach((el) => {
        el.textContent = `${rel.tag_name} · Native macOS SwiftUI · GPLv3`;
      });
      if (pkg && pkg.browser_download_url) {
        document.querySelectorAll("[data-download-btn]").forEach((a) => {
          a.setAttribute("href", pkg.browser_download_url);
        });
      }
    })
    .catch(() => {});
})();

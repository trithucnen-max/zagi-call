(() => {
  "use strict";

  const REPO_LATEST_JSON =
    "https://github.com/trithucnen-max/zagi-call/releases/latest/download/latest.json";
  const GITHUB_API_LATEST =
    "https://api.github.com/repos/trithucnen-max/zagi-call/releases/latest";
  const RELEASES_PAGE = "https://github.com/trithucnen-max/zagi-call/releases";

  // 6 plateau midpoints along the normalized [0..1] GSAP master timeline (duration 5.75)
  const SLIDE_ANCHORS = [0.0, 0.257, 0.431, 0.605, 0.779, 0.953];

  const prefersReducedMotion = window.matchMedia(
    "(prefers-reduced-motion: reduce)"
  ).matches;
  const isDesktopViewport = () => window.innerWidth >= 1024;

  let slideLockEnabled = isDesktopViewport() && !prefersReducedMotion;
  let activeSlide = 0;
  let masterTrigger = null;

  const trackEl = document.getElementById("infinityTrack");
  const craftEl = document.getElementById("craft");
  const prevBtn = document.getElementById("prevSlideBtn");
  const nextBtn = document.getElementById("nextSlideBtn");
  const hudSlider = document.getElementById("hudSlider");
  const hudDots = Array.from(document.querySelectorAll(".hud-dot"));

  // Single-motion GPU pill positioner: moves hudSlider in ONE decisive sweep without mid-scroll bounce
  function syncHudSlider(immediate = false) {
    const activeBtn = hudDots[activeSlide];
    if (!hudSlider || !activeBtn) return;
    if (immediate) {
      hudSlider.style.transition = "none";
    }
    hudSlider.style.width = `${activeBtn.offsetWidth}px`;
    hudSlider.style.transform = `translate3d(${activeBtn.offsetLeft}px, 0, 0)`;
    if (immediate) {
      void hudSlider.offsetWidth;
      hudSlider.style.transition = "";
    }
  }

  function setHudActive(index, immediate = false) {
    const next = Math.max(0, Math.min(SLIDE_ANCHORS.length - 1, index));
    const changed = next !== activeSlide;
    activeSlide = next;
    hudDots.forEach((btn, idx) => {
      btn.classList.toggle("is-active", idx === activeSlide);
    });
    if (changed || immediate || hudSlider?.style.width === "") {
      syncHudSlider(immediate);
    }
  }

  window.addEventListener("resize", () => syncHudSlider(true));

  function nearestSlideIndex(progress) {
    let bestIdx = 0;
    let bestDist = Infinity;
    SLIDE_ANCHORS.forEach((p, idx) => {
      const d = Math.abs(progress - p);
      if (d < bestDist) {
        bestDist = d;
        bestIdx = idx;
      }
    });
    return bestIdx;
  }

  function scrollYForSlide(index) {
    if (!trackEl) return 0;
    const rect = trackEl.getBoundingClientRect();
    const trackTop = window.scrollY + rect.top;
    const scrollable = Math.max(1, trackEl.offsetHeight - window.innerHeight);
    const p = SLIDE_ANCHORS[Math.max(0, Math.min(SLIDE_ANCHORS.length - 1, index))];
    return Math.round(trackTop + scrollable * p);
  }

  let glideRaf = 0;
  let isGliding = false;

  function cancelGlide() {
    if (glideRaf) {
      cancelAnimationFrame(glideRaf);
      glideRaf = 0;
    }
    isGliding = false;
  }

  // Crisp decisive ease-out curve (no mushy double-easing or mid-transition hesitation)
  function decisiveEaseOut(t) {
    return 1 - Math.pow(1 - t, 3.3);
  }

  function computeDecisiveDuration(peakAbsDelta) {
    const normVel = Math.max(0, Math.min(1, (peakAbsDelta - 20) / 160));
    return Number((0.58 - normVel * 0.14).toFixed(3));
  }

  function glideToY(targetY, durationSec, onDone) {
    cancelGlide();
    const startY = window.scrollY;
    const delta = targetY - startY;
    if (Math.abs(delta) < 2) {
      window.scrollTo(0, targetY);
      if (onDone) onDone();
      return;
    }
    isGliding = true;
    const durMs = Math.max(220, durationSec * 1000);
    const t0 = performance.now();

    function tick(now) {
      const elapsed = now - t0;
      const t = Math.min(1, elapsed / durMs);
      const eased = decisiveEaseOut(t);
      window.scrollTo(0, Math.round(startY + delta * eased));
      if (t < 1) {
        glideRaf = requestAnimationFrame(tick);
      } else {
        glideRaf = 0;
        isGliding = false;
        if (onDone) onDone();
      }
    }
    glideRaf = requestAnimationFrame(tick);
  }

  function jumpToSlide(index, peakDelta = 90, quick = false) {
    const clamped = Math.max(0, Math.min(SLIDE_ANCHORS.length - 1, index));
    // Set active HUD pill ONCE right here; ScrollTrigger.onUpdate won't touch it while isGliding!
    setHudActive(clamped);
    const y = scrollYForSlide(clamped);
    const dur = quick ? 0.42 : computeDecisiveDuration(peakDelta);
    glideToY(y, dur);
  }

  function glideToCraftSection(onDone) {
    if (!craftEl) return;
    const targetY = Math.round(window.scrollY + craftEl.getBoundingClientRect().top - 64);
    glideToY(targetY, 0.58, onDone);
  }

  // ---------------------------------------------------------------------------
  // 5-Chapter Multi-Object Parallax Timeline
  // ---------------------------------------------------------------------------
  function initParallaxChoreography() {
    setHudActive(0, true);
    if (prefersReducedMotion || typeof window.gsap === "undefined" || !trackEl) {
      return;
    }
    const { gsap, ScrollTrigger } = window;
    gsap.registerPlugin(ScrollTrigger);
    gsap.defaults({ force3D: true });

    // Cull inactive stages with visibility:hidden so GPU composites at most 1-2 chapters at a time
    gsap.set(["#ch2Stage", "#ch3Stage", "#ch4Stage", "#ch5Stage", "#ch6Stage"], {
      autoAlpha: 0
    });
    gsap.set("#ch1Stage", { autoAlpha: 1 });

    const mobile = !isDesktopViewport();
    const sweepX = mobile ? "5vw" : "7vw";

    gsap.set("#ch2Text", { x: sweepX, y: "2vh", scale: 0.98, autoAlpha: 0 });
    gsap.set("#ch2Ui", { x: "-3.5vw", y: "2.5vh", scale: 0.97, autoAlpha: 0 });
    gsap.set(["#ch2FgL", "#ch2FgR"], { y: "7vh", scale: 0.96, autoAlpha: 0 });

    gsap.set("#ch3Text", { y: "8vh", scale: 0.98, autoAlpha: 0 });
    gsap.set("#ch3Ui", { y: "9vh", scale: 0.97, autoAlpha: 0 });
    gsap.set(["#ch3FgL", "#ch3FgR"], { y: "7vh", scale: 0.96, autoAlpha: 0 });

    gsap.set("#ch4Text", { x: `-${sweepX}`, y: "2vh", scale: 0.98, autoAlpha: 0 });
    gsap.set("#ch4Ui", { x: "3.5vw", y: "2.5vh", scale: 0.97, autoAlpha: 0 });
    gsap.set(["#ch4FgL", "#ch4FgR"], { y: "7vh", scale: 0.96, autoAlpha: 0 });

    gsap.set("#ch5Text", { y: "8vh", scale: 0.98, autoAlpha: 0 });
    gsap.set("#ch5Ui", { y: "9vh", scale: 0.97, autoAlpha: 0 });
    gsap.set(["#ch5FgL", "#ch5FgR"], { y: "7vh", scale: 0.96, autoAlpha: 0 });

    gsap.set("#ch6Text", { scale: 0.98, y: "3vh", autoAlpha: 0 });
    gsap.set("#ch6Ui", { scale: 0.97, y: "4vh", autoAlpha: 0 });
    gsap.set(["#ch6FgL", "#ch6FgR"], { y: "7vh", scale: 0.96, autoAlpha: 0 });

    const tl = gsap.timeline({
      defaults: { ease: "none" },
      scrollTrigger: {
        trigger: "#infinityTrack",
        start: "top top",
        end: "bottom bottom",
        // Zero secondary scrub lag when slide-lock is active -> zero mid-glide stutter!
        scrub: slideLockEnabled ? true : 0.35,
        snap: false,
        onUpdate(self) {
          // Only auto-sync HUD during manual free scrolling, NEVER overwrite mid-glide!
          if (!isGliding) {
            setHudActive(nearestSlideIndex(self.progress));
          }
        }
      }
    });
    masterTrigger = tl.scrollTrigger;

    // Chapter 1 Reading Hold (0.00 -> 0.68)
    tl.to("#ch1Bg", { scale: 1.03, yPercent: 1.2, duration: 0.95 }, 0.0)
      .to("#ch1FgL", { yPercent: -20, xPercent: -3, rotate: -2, scale: 1.04, duration: 0.68 }, 0.0)
      .to("#ch1FgR", { yPercent: -22, xPercent: 3, rotate: 2, scale: 1.04, duration: 0.68 }, 0.0);

    // Relay 1 -> 2 (0.68 -> 1.24)
    tl.to("#ch2Stage", { autoAlpha: 1, duration: 0.02 }, 0.68)
      .to("#ch1Text", { scale: 0.97, y: "-3vh", autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 0.68)
      .to("#ch1Ui", { y: "-4vh", scale: 0.97, autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 0.68)
      .to(["#ch1FgL", "#ch1FgR"], { yPercent: -40, scale: 1.12, autoAlpha: 0, duration: 0.42, ease: "sine.in" }, 0.68)
      .to("#ch1Stage", { autoAlpha: 0, duration: 0.46, ease: "sine.inOut" }, 0.72)
      .to("#ch2Text", { x: "0vw", y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power3.out" }, 0.86)
      .to("#ch2Ui", { x: "0vw", y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 0.88)
      .to(["#ch2FgL", "#ch2FgR"], { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 0.88);

    // Chapter 2 Reading Hold Plateau (1.24 -> 1.72)
    tl.to("#ch2Bg", { scale: 1.03, yPercent: 1.2, duration: 1.0 }, 0.9)
      .to("#ch2FgL", { yPercent: -18, xPercent: -3, rotate: -1.5, duration: 0.82 }, 1.26)
      .to("#ch2FgR", { yPercent: -20, xPercent: 3, rotate: 1.5, duration: 0.82 }, 1.26);

    // Relay 2 -> 3 (1.70 -> 2.24)
    tl.to("#ch3Stage", { autoAlpha: 1, duration: 0.02 }, 1.7)
      .to("#ch2Text", { x: "-3.5vw", autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 1.7)
      .to("#ch2Ui", { y: "-4vh", scale: 0.97, autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 1.7)
      .to(["#ch2FgL", "#ch2FgR"], { yPercent: -40, scale: 1.12, autoAlpha: 0, duration: 0.42, ease: "sine.in" }, 1.7)
      .to("#ch2Stage", { autoAlpha: 0, duration: 0.46, ease: "sine.inOut" }, 1.74)
      .to("#ch3Text", { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 1.88)
      .to("#ch3Ui", { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 1.9)
      .to(["#ch3FgL", "#ch3FgR"], { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 1.9);

    // Chapter 3 Reading Hold Plateau (2.26 -> 2.72)
    tl.to("#ch3Bg", { scale: 1.03, yPercent: 1.2, duration: 1.0 }, 1.9)
      .to("#ch3FgL", { yPercent: -18, xPercent: -3, rotate: -1.5, duration: 0.82 }, 2.28)
      .to("#ch3FgR", { yPercent: -20, xPercent: 3, rotate: 1.5, duration: 0.82 }, 2.28);

    // Relay 3 -> 4 (2.70 -> 3.24)
    tl.to("#ch4Stage", { autoAlpha: 1, duration: 0.02 }, 2.7)
      .to("#ch3Text", { y: "-4.5vh", autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 2.7)
      .to("#ch3Ui", { y: "-4.5vh", scale: 0.97, autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 2.7)
      .to(["#ch3FgL", "#ch3FgR"], { yPercent: -40, scale: 1.12, autoAlpha: 0, duration: 0.42, ease: "sine.in" }, 2.7)
      .to("#ch3Stage", { autoAlpha: 0, duration: 0.46, ease: "sine.inOut" }, 2.74)
      .to("#ch4Text", { x: "0vw", y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power3.out" }, 2.88)
      .to("#ch4Ui", { x: "0vw", y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 2.9)
      .to(["#ch4FgL", "#ch4FgR"], { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 2.9);

    // Chapter 4 Reading Hold Plateau (3.26 -> 3.72)
    tl.to("#ch4Bg", { scale: 1.03, yPercent: 1.2, duration: 1.0 }, 2.9)
      .to("#ch4FgL", { yPercent: -16, xPercent: -3, duration: 0.82 }, 3.28)
      .to("#ch4FgR", { yPercent: -20, xPercent: 3, rotate: 1.5, duration: 0.82 }, 3.28);

    // Relay 4 -> 5 (3.70 -> 4.24)
    tl.to("#ch5Stage", { autoAlpha: 1, duration: 0.02 }, 3.7)
      .to("#ch4Text", { x: "3.5vw", autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 3.7)
      .to("#ch4Ui", { y: "-4vh", scale: 0.97, autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 3.7)
      .to(["#ch4FgL", "#ch4FgR"], { yPercent: -40, scale: 1.12, autoAlpha: 0, duration: 0.42, ease: "sine.in" }, 3.7)
      .to("#ch4Stage", { autoAlpha: 0, duration: 0.46, ease: "sine.inOut" }, 3.74)
      .to("#ch5Text", { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 3.88)
      .to("#ch5Ui", { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 3.9)
      .to(["#ch5FgL", "#ch5FgR"], { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 3.9);

    // Chapter 5 Reading Hold Plateau (4.26 -> 4.72)
    tl.to("#ch5Bg", { scale: 1.03, yPercent: 1.2, duration: 1.0 }, 3.9)
      .to("#ch5FgL", { yPercent: -16, xPercent: -3, duration: 0.82 }, 4.28)
      .to("#ch5FgR", { yPercent: -18, xPercent: 3, rotate: 1.5, duration: 0.82 }, 4.28);

    // Relay 5 -> 6 (4.70 -> 5.20)
    tl.to("#ch6Stage", { autoAlpha: 1, duration: 0.02 }, 4.7)
      .to("#ch5Text", { y: "-4vh", autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 4.7)
      .to("#ch5Ui", { y: "-4vh", scale: 0.97, autoAlpha: 0, duration: 0.32, ease: "power1.in" }, 4.7)
      .to(["#ch5FgL", "#ch5FgR"], { yPercent: -40, scale: 1.12, autoAlpha: 0, duration: 0.42, ease: "sine.in" }, 4.7)
      .to("#ch5Stage", { autoAlpha: 0, duration: 0.46, ease: "sine.inOut" }, 4.74)
      .to("#ch6Text", { scale: 1.0, y: "0vh", autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 4.86)
      .to("#ch6Ui", { scale: 1.0, y: "0vh", autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 4.88)
      .to(["#ch6FgL", "#ch6FgR"], { y: "0vh", scale: 1.0, autoAlpha: 1, duration: 0.36, ease: "power2.out" }, 4.88);

    // Chapter 6 Reading Hold Plateau until track end (5.20 -> 5.75)
    tl.to("#ch6Bg", { scale: 1.025, yPercent: 1.0, duration: 0.85 }, 4.9)
      .to("#ch6FgL", { yPercent: -14, xPercent: -2, duration: 0.55 }, 5.2)
      .to("#ch6FgR", { yPercent: -16, xPercent: 2, duration: 0.55 }, 5.2);
  }

  // ---------------------------------------------------------------------------
  // Decisive Slide Controller + Full-Section Opening Past Final Slide
  // ---------------------------------------------------------------------------
  let gestureLocked = false;
  let lastWheelTs = 0;
  let lastWheelDir = 0;
  let trailingAbsAvg = 0;
  let accumDelta = 0;

  function normalizeWheelDelta(ev) {
    let dy = ev.deltaY;
    if (ev.deltaMode === 1) dy *= 36;
    else if (ev.deltaMode === 2) dy *= window.innerHeight * 0.85;
    return dy;
  }

  function isInsideStickyZone() {
    if (!trackEl) return false;
    const rect = trackEl.getBoundingClientRect();
    return rect.top <= 4 && rect.bottom >= window.innerHeight - 4;
  }

  window.addEventListener(
    "wheel",
    (ev) => {
      if (!slideLockEnabled || prefersReducedMotion || !isDesktopViewport() || !trackEl) {
        return;
      }
      if (ev.ctrlKey || Math.abs(ev.deltaX) > Math.abs(ev.deltaY)) {
        return;
      }

      const dy = normalizeWheelDelta(ev);
      const absDy = Math.abs(dy);
      if (absDy < 0.5) return;

      const dir = dy > 0 ? 1 : -1;
      const now = performance.now();
      const gapMs = now - lastWheelTs;
      lastWheelTs = now;

      const inZone = isInsideStickyZone();

      // Outside sticky stage: if user is near the top of #craft and scrolls UP, snap cleanly back to Slide 5
      if (!inZone) {
        if (dir < 0 && !isGliding && craftEl) {
          const craftTop = craftEl.getBoundingClientRect().top;
          if (craftTop >= -36 && craftTop <= window.innerHeight * 0.45) {
            ev.preventDefault();
            gestureLocked = true;
            lastWheelDir = dir;
            trailingAbsAvg = absDy;
            jumpToSlide(SLIDE_ANCHORS.length - 1, absDy);
          }
        }
        return;
      }

      ev.preventDefault();

      if (gestureLocked) {
        const freshAccel = absDy > Math.max(26, trailingAbsAvg * 2.1 + 10);
        if (!isGliding && (gapMs >= 135 || dir !== lastWheelDir || freshAccel)) {
          gestureLocked = false;
          accumDelta = 0;
        } else {
          trailingAbsAvg = trailingAbsAvg * 0.72 + absDy * 0.28;
          return;
        }
      }

      if (gapMs > 170 || dir !== lastWheelDir) {
        accumDelta = 0;
      }
      lastWheelDir = dir;
      accumDelta += dy;
      trailingAbsAvg = absDy;

      if (Math.abs(accumDelta) >= 26) {
        const nextIdx = activeSlide + dir;
        accumDelta = 0;

        // Scrolling past Slide 5 -> open the ENTIRE #craft section into full view immediately!
        if (nextIdx >= SLIDE_ANCHORS.length) {
          gestureLocked = true;
          glideToCraftSection(() => {
            gestureLocked = false;
          });
          return;
        }
        if (nextIdx < 0) {
          return;
        }
        gestureLocked = true;
        jumpToSlide(nextIdx, absDy);
      }
    },
    { passive: false }
  );

  window.addEventListener("keydown", (ev) => {
    if (!slideLockEnabled || prefersReducedMotion || !isInsideStickyZone()) return;
    if (["INPUT", "TEXTAREA", "SELECT", "BUTTON"].includes(document.activeElement?.tagName)) return;
    if (ev.key === "ArrowDown" || ev.key === "PageDown") {
      ev.preventDefault();
      if (activeSlide < SLIDE_ANCHORS.length - 1) {
        jumpToSlide(activeSlide + 1, 130, true);
      } else {
        glideToCraftSection();
      }
    } else if (ev.key === "ArrowUp" || ev.key === "PageUp") {
      if (activeSlide > 0) {
        ev.preventDefault();
        jumpToSlide(activeSlide - 1, 130, true);
      }
    }
  });

  hudDots.forEach((btn) => {
    btn.addEventListener("click", () => {
      const idx = Number(btn.dataset.slide || 0);
      jumpToSlide(idx, 120, true);
    });
  });

  prevBtn?.addEventListener("click", () => {
    jumpToSlide(Math.max(0, activeSlide - 1), 120, true);
  });

  nextBtn?.addEventListener("click", () => {
    if (activeSlide >= SLIDE_ANCHORS.length - 1) {
      glideToCraftSection();
    } else {
      jumpToSlide(activeSlide + 1, 120, true);
    }
  });

  document.querySelectorAll("[data-jump]").forEach((link) => {
    link.addEventListener("click", (ev) => {
      const idx = Number(link.getAttribute("data-jump"));
      if (!Number.isNaN(idx)) {
        ev.preventDefault();
        jumpToSlide(idx, 130, true);
      }
    });
  });

  document.querySelectorAll('a[href="#download"], a[href="#craft"]').forEach((link) => {
    link.addEventListener("click", (ev) => {
      const id = link.getAttribute("href").slice(1);
      const target = document.getElementById(id);
      if (target) {
        ev.preventDefault();
        glideToY(Math.round(window.scrollY + target.getBoundingClientRect().top - 64), 0.56);
      }
    });
  });

  // ---------------------------------------------------------------------------
  // Slide 2: Interactive 4-Tab Call Experience Showcase
  // ---------------------------------------------------------------------------
  const CALL_TAB_ITEMS = {
    group: {
      title: "Gọi nhóm & Chia sẻ màn hình",
      badge: "Pure Rust · Opus · H.264 · SRTP",
      src: "./assets/calls/call_group.webp",
      srcset: "./assets/calls/call_group_sm.webp 880w, ./assets/calls/call_group.webp 1320w",
      alt: "Cửa sổ gọi nhóm và chia sẻ màn hình thuần Rust của Zagi Call",
      desc: "Hỗ trợ trọn vẹn gọi thoại, gọi video 1:1 và hội thoại nhóm nhiều người kèm chia sẻ màn hình 1080p, chọn thiết bị âm thanh/camera ngay trong cuộc gọi."
    },
    incoming: {
      title: "Gọi 1:1 & Từ chối gửi tin nhắn nhanh",
      badge: "Hover Từ chối · Chọn gửi ngay",
      src: "./assets/calls/call_incoming_qr.webp",
      srcset: "./assets/calls/call_incoming_qr_sm.webp 880w, ./assets/calls/call_incoming_qr.webp 1320w",
      alt: "Cửa sổ cuộc gọi đến kèm popover Từ chối và gửi tin nhắn nhanh cùng cuộc gọi video 1:1",
      desc: "Cửa sổ cuộc gọi đến gọn nổi bật với nút Trả lời không camera, Trả lời video và popover Từ chối & gửi tin nhắn nhanh hiện ra ngay khi rê chuột."
    },
    pill: {
      title: "Popover cuộc gọi gọn trong chat",
      badge: "Neo mép phải · Kéo thả tự do",
      src: "./assets/calls/call_pill_chat.webp",
      srcset: "./assets/calls/call_pill_chat_sm.webp 880w, ./assets/calls/call_pill_chat.webp 1320w",
      alt: "Tab nổi cuộc gọi gọn neo mép phải trên khung chat thật của Zagi Call kèm bong bóng lịch sử cuộc gọi",
      desc: "Khi quay lại cửa sổ chat, tab nổi cuộc gọi neo gọn ở mép phải cho phép kéo lên/xuống và rê chuột mở nhanh nút Mời thêm người, tắt Micro hoặc Kết thúc."
    },
    setup: {
      title: "Cài đặt Phản hồi & 12 Nhạc chuông",
      badge: "Ảnh chụp thực tế GPUI",
      src: "./assets/calls/call_setup.webp",
      srcset: "./assets/calls/call_setup_sm.webp 900w, ./assets/calls/call_setup.webp 1260w",
      alt: "Ảnh chụp thật thiết lập Phản hồi nhanh khi từ chối cuộc gọi và kho 12 nhạc chuông, 14 âm thông báo",
      desc: "Tùy biến tối đa 5 câu trả lời mẫu khi bận và chọn riêng trong kho 12 nhạc chuông cuộc gọi, 14 âm thông báo tích hợp sẵn ngay trong Thiết lập Zagi Call."
    }
  };

  function selectCallTab(key) {
    const item = CALL_TAB_ITEMS[key];
    if (!item) return;
    document.querySelectorAll(".call-tab").forEach((btn) => {
      const active = btn.dataset.callTab === key;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", String(active));
    });
    const img = document.getElementById("callTabImg");
    const title = document.getElementById("callTabTitle");
    const badge = document.getElementById("callTabBadge");
    const desc = document.getElementById("callTabDesc");
    if (title) title.textContent = item.title;
    if (badge) badge.textContent = item.badge;
    if (desc) desc.textContent = item.desc;
    if (img) {
      img.src = item.src;
      img.srcset = item.srcset;
      img.alt = item.alt;
    }
  }

  document.querySelectorAll(".call-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (btn.dataset.callTab) selectCallTab(btn.dataset.callTab);
    });
  });

  // ---------------------------------------------------------------------------
  // Interactive Real-App Feature Gallery (`#gallery`)
  // ---------------------------------------------------------------------------
  const GALLERY_ITEMS = {
    storage: {
      title: "Quản lý dữ liệu & dung lượng",
      src: "./assets/gallery/gal_storage.webp",
      srcset: "./assets/gallery/gal_storage_sm.webp 640w, ./assets/gallery/gal_storage.webp 773w",
      alt: "Ảnh chụp thật giao diện Quản lý dữ liệu và dung lượng của Zagi Call",
      desc: "Phân tách rõ dung lượng tệp hội thoại, cache ảnh xem trước và cơ sở dữ liệu tin nhắn. Dọn sạch hàng GB bộ nhớ đệm mà không ảnh hưởng lịch sử trò chuyện hay tệp đã tải về máy."
    },
    groups: {
      title: "Quản lý nhóm & rời nhóm im lặng",
      src: "./assets/gallery/gal_groups.webp",
      srcset: "./assets/gallery/gal_groups_sm.webp 680w, ./assets/gallery/gal_groups.webp 960w",
      alt: "Ảnh chụp thật giao diện Quản lý nhóm và rời nhóm trong im lặng của Zagi Call",
      desc: "Lọc nhanh các nhóm im ắng hơn 3 tháng, 6 tháng, 1 năm hoặc nhóm bạn chưa từng nhắn, sau đó chọn rời nhiều nhóm trong im lặng chỉ trong một lượt."
    },
    friends: {
      title: "Quản lý bạn bè & tương tác",
      src: "./assets/gallery/gal_friends.webp",
      srcset: "./assets/gallery/gal_friends_sm.webp 680w, ./assets/gallery/gal_friends.webp 960w",
      alt: "Ảnh chụp thật giao diện Quản lý bạn bè và tương tác của Zagi Call",
      desc: "Thống kê trực quan số bạn bè chưa từng nhắn hoặc lâu không tương tác, hỗ trợ lọc theo nhãn phân loại màu sắc để dọn gọn danh bạ nhanh chóng."
    },
    polls: {
      title: "Tạo bình chọn tương tự 1 click",
      src: "./assets/gallery/gal_polls.webp",
      srcset: "./assets/gallery/gal_polls_sm.webp 540w, ./assets/gallery/gal_polls.webp 630w",
      alt: "Ảnh chụp thật menu Tạo bình chọn tương tự và danh sách tin ghim của Zagi Call",
      desc: "Nhân bản nhanh các bình chọn lặp lại hằng tuần như đặt cơm văn phòng, lịch họp nhóm ngay từ khung Thông tin nhóm mà không phải gõ lại từng phương án."
    },
    lightbox: {
      title: "Trình xem ảnh toàn màn hình",
      src: "./assets/gallery/gal_lightbox.webp",
      srcset: "./assets/gallery/gal_lightbox_sm.webp 740w, ./assets/gallery/gal_lightbox.webp 999w",
      alt: "Ảnh chụp thật trình xem ảnh Lightbox toàn màn hình của Zagi Call",
      desc: "Xem trọn bộ ảnh trong hội thoại với dải thumbnail cuộn nhanh phía dưới, hỗ trợ thu phóng 100%, xoay ảnh, sao chép và lưu về máy tức thì."
    }
  };

  function selectGalleryItem(key) {
    const item = GALLERY_ITEMS[key];
    if (!item) return;
    document.querySelectorAll(".util-tab").forEach((btn) => {
      const active = btn.dataset.gal === key;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", String(active));
    });
    const img = document.getElementById("galImg");
    const title = document.getElementById("galTitle");
    const desc = document.getElementById("galDesc");
    if (title) title.textContent = item.title;
    if (desc) desc.textContent = item.desc;
    if (img) {
      img.src = item.src;
      img.srcset = item.srcset;
      img.alt = item.alt;
    }
  }

  document.querySelectorAll(".util-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (btn.dataset.gal) selectGalleryItem(btn.dataset.gal);
    });
  });

  // ---------------------------------------------------------------------------
  // Balanced Multi-Platform OS Download Deck (Clean Extension Labels Only)
  // ---------------------------------------------------------------------------
  const OS_CATALOG = {
    windows: {
      name: "Windows",
      archTitle: "10 / 11 x64 · DirectX GPUI",
      primaryUrl: `${RELEASES_PAGE}/latest`,
      sizeLabel: "",
      packages: [
        { label: ".exe", url: `${RELEASES_PAGE}/latest` },
        { label: ".zip", url: `${RELEASES_PAGE}/latest` }
      ]
    },
    macos: {
      name: "macOS",
      archTitle: "Apple Silicon & Intel · Metal GPUI",
      primaryUrl: `${RELEASES_PAGE}/latest`,
      sizeLabel: "",
      packages: [
        { label: ".dmg", url: `${RELEASES_PAGE}/latest` },
        { label: ".tar.gz", url: `${RELEASES_PAGE}/latest` }
      ]
    },
    linux: {
      name: "Linux",
      archTitle: "x86_64 · Wayland & X11 · Vulkan GPUI",
      primaryUrl: `${RELEASES_PAGE}/latest`,
      sizeLabel: "",
      packages: [
        { label: ".AppImage", url: `${RELEASES_PAGE}/latest` },
        { label: ".deb", url: `${RELEASES_PAGE}/latest` },
        { label: ".rpm", url: `${RELEASES_PAGE}/latest` }
      ]
    }
  };

  let detectedOs = "windows";
  let selectedOs = "windows";
  let releaseVersion = "";

  function detectVisitorOs() {
    const ua = (
      navigator.userAgentData?.platform ||
      navigator.platform ||
      navigator.userAgent ||
      ""
    ).toLowerCase();
    if (ua.includes("win")) return "windows";
    if (ua.includes("mac") || ua.includes("darwin")) return "macos";
    if (ua.includes("linux") || ua.includes("x11")) return "linux";
    return "windows";
  }

  function formatBytes(bytes) {
    if (!bytes || bytes <= 0) return "";
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function renderSelectedOs(osKey) {
    selectedOs = OS_CATALOG[osKey] ? osKey : "windows";
    const info = OS_CATALOG[selectedOs];

    document.querySelectorAll(".os-tab").forEach((tab) => {
      const active = tab.dataset.osTab === selectedOs;
      tab.classList.toggle("is-selected", active);
      tab.setAttribute("aria-selected", String(active));
    });

    const archEl = document.getElementById("osArchTitle");
    const detectEl = document.getElementById("osDetectBadge");
    const primaryBtn = document.getElementById("primaryOsDownload");
    const primaryLabel = document.getElementById("primaryOsLabel");
    const pkgRow = document.getElementById("activePkgLinks");

    if (archEl) archEl.textContent = info.archTitle;
    if (detectEl) {
      detectEl.classList.toggle("is-hidden", selectedOs !== detectedOs);
    }
    if (primaryBtn) primaryBtn.href = info.primaryUrl || RELEASES_PAGE;
    if (primaryLabel) {
      const ver = releaseVersion ? ` · ${releaseVersion}` : "";
      const sz = info.sizeLabel ? ` (${info.sizeLabel})` : "";
      primaryLabel.textContent = `Tải về ngay!${ver}${sz}`;
    }

    if (pkgRow) {
      pkgRow.innerHTML = "";
      info.packages.forEach((pkg) => {
        const a = document.createElement("a");
        a.href = pkg.url || RELEASES_PAGE;
        a.className = "pkg-pill";
        a.target = "_blank";
        a.rel = "noopener noreferrer";
        a.textContent = pkg.label;
        pkgRow.appendChild(a);
      });
    }
  }

  document.querySelectorAll(".os-tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      const osKey = tab.dataset.osTab;
      if (osKey) renderSelectedOs(osKey);
    });
  });

  function applyLatestJson(manifest) {
    if (manifest.version) {
      releaseVersion = `v${String(manifest.version).replace(/^v/, "")}`;
    }
    const platforms = manifest.platforms || {};
    const pick = (prefix) =>
      Object.entries(platforms).find(([k]) => k.toLowerCase().startsWith(prefix))?.[1];

    const linuxEntry = pick("linux");
    const winEntry = pick("windows");
    const macEntry = pick("darwin") || pick("macos");

    const updateReleaseMeta = () => {
      const metaText = document.getElementById("releaseMetaText");
      if (metaText && releaseVersion) {
        metaText.textContent = `Phiên bản mới nhất ${releaseVersion} trên GitHub Releases.`;
      }
    };

    if (linuxEntry?.url) {
      OS_CATALOG.linux.primaryUrl = linuxEntry.url;
      OS_CATALOG.linux.sizeLabel = formatBytes(linuxEntry.size);
      const appImgPkg = OS_CATALOG.linux.packages.find((p) => p.label === ".AppImage");
      if (appImgPkg) appImgPkg.url = linuxEntry.url;
    }
    if (winEntry?.url) {
      OS_CATALOG.windows.primaryUrl = winEntry.url;
      OS_CATALOG.windows.sizeLabel = formatBytes(winEntry.size);
      const zipPkg = OS_CATALOG.windows.packages.find((p) => p.label === ".zip");
      if (zipPkg) zipPkg.url = winEntry.url;
    }
    if (macEntry?.url) {
      OS_CATALOG.macos.primaryUrl = macEntry.url;
      OS_CATALOG.macos.sizeLabel = formatBytes(macEntry.size);
      const tarPkg = OS_CATALOG.macos.packages.find((p) => p.label === ".tar.gz");
      if (tarPkg) tarPkg.url = macEntry.url;
    }

    updateReleaseMeta();
  }

  function applyGithubRelease(rel) {
    const assets = Array.isArray(rel.assets) ? rel.assets : [];
    if (!assets.length) return;
    if (rel.tag_name) {
      releaseVersion = rel.tag_name;
      const metaText = document.getElementById("releaseMetaText");
      if (metaText) {
        metaText.textContent = `Phiên bản mới nhất ${releaseVersion} trên GitHub Releases.`;
      }
    }

    const cleanExtLabel = (name, multiMac = false) => {
      const lower = name.toLowerCase();
      if (lower.endsWith(".appimage")) return ".AppImage";
      if (lower.endsWith(".deb")) return ".deb";
      if (lower.endsWith(".rpm")) return ".rpm";
      if (lower.endsWith(".msi")) return ".msi";
      if (lower.endsWith(".exe")) return ".exe";
      if (lower.endsWith(".zip")) return ".zip";
      const macTag = multiMac
        ? /arm64|aarch64/.test(lower)
          ? " (Apple Silicon)"
          : /x64|x86_64|intel/.test(lower)
            ? " (Intel)"
            : ""
        : "";
      if (lower.endsWith(".dmg")) return `.dmg${macTag}`;
      if (lower.endsWith(".app.tar.gz") || lower.endsWith(".tar.gz")) return `.tar.gz${macTag}`;
      return name;
    };

    const linuxRank = (name) => {
      const l = name.toLowerCase();
      if (l.endsWith(".appimage")) return 0;
      if (l.endsWith(".deb")) return 1;
      if (l.endsWith(".rpm")) return 2;
      return 9;
    };
    const winRank = (name) => {
      const l = name.toLowerCase();
      if (l.endsWith(".exe")) return 0;
      if (l.endsWith(".msi")) return 1;
      if (l.endsWith(".zip")) return 2;
      return 9;
    };
    const macRank = (name) => {
      const l = name.toLowerCase();
      const isDmg = l.endsWith(".dmg");
      const isArm = /arm64|aarch64/.test(l);
      if (isDmg && isArm) return 0;
      if (isDmg) return 1;
      if (isArm) return 2;
      return 3;
    };

    const linuxAssets = assets
      .filter((a) => /\.(appimage|deb|rpm)$/i.test(a.name))
      .sort((a, b) => linuxRank(a.name) - linuxRank(b.name));
    const winAssets = assets
      .filter((a) => /\.(zip|exe|msi)$/i.test(a.name) && /win|x64|portable|setup/i.test(a.name))
      .sort((a, b) => winRank(a.name) - winRank(b.name));
    const macAssets = assets
      .filter((a) => /\.(dmg|tar\.gz)$/i.test(a.name) && /mac|darwin|apple|aarch64|universal/i.test(a.name))
      .sort((a, b) => macRank(a.name) - macRank(b.name));

    if (linuxAssets.length) {
      const pref = linuxAssets.find((a) => /\.appimage$/i.test(a.name)) || linuxAssets[0];
      OS_CATALOG.linux.primaryUrl = pref.browser_download_url;
      OS_CATALOG.linux.sizeLabel = formatBytes(pref.size) || OS_CATALOG.linux.sizeLabel;
      OS_CATALOG.linux.packages = linuxAssets.map((a) => ({
        label: cleanExtLabel(a.name),
        url: a.browser_download_url
      }));
    }
    if (winAssets.length) {
      const pref = winAssets.find((a) => /\.exe$/i.test(a.name)) || winAssets[0];
      OS_CATALOG.windows.primaryUrl = pref.browser_download_url;
      OS_CATALOG.windows.sizeLabel = formatBytes(pref.size) || OS_CATALOG.windows.sizeLabel;
      OS_CATALOG.windows.packages = winAssets.map((a) => ({
        label: cleanExtLabel(a.name),
        url: a.browser_download_url
      }));
    }
    if (macAssets.length) {
      const multiMac = macAssets.filter((a) => /\.dmg$/i.test(a.name)).length > 1;
      const pref =
        macAssets.find((a) => /arm64|aarch64/i.test(a.name) && /\.dmg$/i.test(a.name)) ||
        macAssets.find((a) => /\.dmg$/i.test(a.name)) ||
        macAssets[0];
      OS_CATALOG.macos.primaryUrl = pref.browser_download_url;
      OS_CATALOG.macos.sizeLabel = formatBytes(pref.size) || OS_CATALOG.macos.sizeLabel;
      OS_CATALOG.macos.packages = macAssets.map((a) => ({
        label: cleanExtLabel(a.name, multiMac),
        url: a.browser_download_url
      }));
    }
  }

  async function hydrateLatestRelease() {
    detectedOs = detectVisitorOs();
    renderSelectedOs(detectedOs);

    let hasManifest = false;
    try {
      const res = await fetch(REPO_LATEST_JSON, { cache: "no-store" });
      if (res.ok) {
        applyLatestJson(await res.json());
        hasManifest = true;
      }
    } catch (_) {
      // Repo may not have a public release published yet
    }

    try {
      const apiRes = await fetch(GITHUB_API_LATEST, {
        headers: { Accept: "application/vnd.github+json" }
      });
      if (apiRes.ok) {
        applyGithubRelease(await apiRes.json());
      } else if (!hasManifest) {
        OS_CATALOG.linux.primaryUrl = RELEASES_PAGE;
        OS_CATALOG.windows.primaryUrl = RELEASES_PAGE;
        OS_CATALOG.macos.primaryUrl = RELEASES_PAGE;
      }
    } catch (_) {
      if (!hasManifest) {
        OS_CATALOG.linux.primaryUrl = RELEASES_PAGE;
        OS_CATALOG.windows.primaryUrl = RELEASES_PAGE;
        OS_CATALOG.macos.primaryUrl = RELEASES_PAGE;
      }
    }

    renderSelectedOs(selectedOs);
  }

  window.addEventListener("DOMContentLoaded", () => {
    hydrateLatestRelease();
    requestAnimationFrame(() => {
      initParallaxChoreography();
      syncHudSlider(true);
    });
  });
})();

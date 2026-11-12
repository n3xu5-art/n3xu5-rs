// Sign in with n3xu5, and building a site on it: course behaviour. No inline handlers anywhere; everything is wired here.
// The page is complete without this file: it only adds quizzes, steppers, chat replay and tooltips.
(function () {
  "use strict";
  document.documentElement.classList.add("js");

  // Quizzes: <div class="quiz"> with <button data-quiz-opt data-correct="true|false"> and a .feedback line.
  document.querySelectorAll(".quiz").forEach(function (quiz) {
    var feedback = quiz.querySelector(".feedback");
    var answer = quiz.querySelector(".answer");
    quiz.querySelectorAll("button[data-quiz-opt]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var ok = btn.getAttribute("data-correct") === "true";
        btn.classList.remove("right", "wrong");
        btn.classList.add(ok ? "right" : "wrong");
        if (feedback) {
          feedback.textContent = (ok ? "Right. " : "Not that one. ") + (btn.getAttribute("data-why") || "");
        }
        if (ok) {
          quiz.querySelectorAll("button[data-quiz-opt]").forEach(function (b) {
            b.disabled = true;
          });
          if (answer) answer.classList.add("show");
        }
      });
    });
  });

  // Flow steppers: <div class="flow"> <ol><li>..</li></ol> and Back / Next / Play buttons.
  document.querySelectorAll(".flow").forEach(function (flow) {
    var items = Array.prototype.slice.call(flow.querySelectorAll("ol > li"));
    var at = -1;
    var timer = null;
    function show(i) {
      at = Math.max(-1, Math.min(items.length - 1, i));
      items.forEach(function (li, n) {
        li.classList.toggle("on", n <= at);
      });
    }
    function stop() {
      if (timer) { clearInterval(timer); timer = null; }
    }
    var next = flow.querySelector("[data-flow-next]");
    var back = flow.querySelector("[data-flow-back]");
    var play = flow.querySelector("[data-flow-play]");
    if (next) next.addEventListener("click", function () { stop(); show(at + 1); });
    if (back) back.addEventListener("click", function () { stop(); show(at - 1); });
    if (play) play.addEventListener("click", function () {
      stop();
      show(-1);
      timer = setInterval(function () {
        if (at >= items.length - 1) { stop(); return; }
        show(at + 1);
      }, 900);
    });
    show(items.length - 1); // start fully shown; "Play" restarts from the top
  });

  // Group chats: <div class="chat"> with <li class="msg"> and a [data-chat-next] / [data-chat-reset] button.
  document.querySelectorAll(".chat").forEach(function (chat) {
    var msgs = Array.prototype.slice.call(chat.querySelectorAll(".msg"));
    var shown = 0;
    function render() {
      msgs.forEach(function (m, i) { m.classList.toggle("shown", i < shown); });
      var nb = chat.querySelector("[data-chat-next]");
      if (nb) nb.disabled = shown >= msgs.length;
    }
    var next = chat.querySelector("[data-chat-next]");
    var reset = chat.querySelector("[data-chat-reset]");
    if (next) next.addEventListener("click", function () { shown = Math.min(msgs.length, shown + 1); render(); });
    if (reset) reset.addEventListener("click", function () { shown = 0; render(); });
    shown = 1;
    render();
  });

  // Glossary tooltips: <span class="term" tabindex="0" data-def="..."> shows on hover, focus or click.
  var tip = null;
  function hideTip() {
    if (tip) { tip.remove(); tip = null; }
  }
  function showTip(el) {
    hideTip();
    tip = document.createElement("div");
    tip.className = "tip";
    tip.setAttribute("role", "tooltip");
    tip.id = "tip-live";
    tip.textContent = el.getAttribute("data-def");
    document.body.appendChild(tip);
    var r = el.getBoundingClientRect();
    tip.style.top = window.scrollY + r.bottom + 6 + "px";
    tip.style.left = Math.max(8, Math.min(window.scrollX + r.left, window.innerWidth - 300)) + "px";
    el.setAttribute("aria-describedby", "tip-live");
  }
  document.querySelectorAll(".term").forEach(function (el) {
    el.addEventListener("mouseenter", function () { showTip(el); });
    el.addEventListener("focus", function () { showTip(el); });
    el.addEventListener("click", function () { showTip(el); });
    el.addEventListener("mouseleave", hideTip);
    el.addEventListener("blur", hideTip);
  });
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape") hideTip();
  });

  // Reading progress bar.
  var bar = document.querySelector(".progress");
  if (bar) {
    window.addEventListener("scroll", function () {
      var h = document.documentElement;
      var max = h.scrollHeight - h.clientHeight;
      bar.style.width = (max > 0 ? (h.scrollTop / max) * 100 : 0) + "%";
    }, { passive: true });
  }
})();

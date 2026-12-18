"use strict";

const $ = (id) => document.getElementById(id);

const views = {
  login: $("login-view"),
  app: $("app-view"),
};

const loginForm = $("login-form");
const loginError = $("login-error");
const newThoughtForm = $("new-thought-form");
const formError = $("form-error");
const listError = $("list-error");
const thoughtsEl = $("thoughts");
const emptyEl = $("empty");
const countEl = $("count");
const liveEl = $("live");
const refreshBtn = $("refresh");
const logoutBtn = $("logout");

let events = null;
let reloadTimer = null;

async function api(path, options = {}) {
  const opts = { credentials: "same-origin", ...options };
  if (opts.body !== undefined && !opts.headers) {
    opts.headers = { "content-type": "application/json" };
  }
  const res = await fetch(path, opts);
  if (res.status === 401) {
    const err = new Error("unauthorized");
    err.unauthorized = true;
    throw err;
  }
  if (!res.ok) {
    let message = `Request failed (${res.status})`;
    try {
      const data = await res.json();
      if (data && data.error) message = data.error;
    } catch (_) {
      /* keep default message */
    }
    throw new Error(message);
  }
  return res;
}

function show(el, visible) {
  el.hidden = !visible;
}

function setError(el, message) {
  if (message) {
    el.textContent = message;
    el.hidden = false;
  } else {
    el.textContent = "";
    el.hidden = true;
  }
}

function formatTime(seconds) {
  if (!seconds) return "";
  const date = new Date(seconds * 1000);
  const now = Date.now();
  const diff = Math.round((now - date.getTime()) / 1000);
  if (diff >= 0 && diff < 60) return "just now";
  if (diff >= 0 && diff < 3600) return `${Math.round(diff / 60)}m ago`;
  if (diff >= 0 && diff < 86400) return `${Math.round(diff / 3600)}h ago`;
  return date.toLocaleString();
}

function showLogin() {
  stopEvents();
  show(views.app, false);
  show(views.login, true);
  setError(loginError, "");
  $("password").value = "";
}

function showApp() {
  show(views.login, false);
  show(views.app, true);
}

function stopEvents() {
  if (events) {
    events.close();
    events = null;
  }
  liveEl.classList.remove("on");
}

function startEvents() {
  stopEvents();
  events = new EventSource("/api/events");
  events.addEventListener("domain", () => scheduleReload());
  events.onopen = () => liveEl.classList.add("on");
  events.onerror = () => liveEl.classList.remove("on");
}

function scheduleReload() {
  clearTimeout(reloadTimer);
  reloadTimer = setTimeout(() => {
    loadThoughts().catch(() => {});
  }, 150);
}

function renderThoughts(thoughts) {
  thoughtsEl.replaceChildren();
  countEl.textContent = thoughts.length ? `(${thoughts.length})` : "";
  show(emptyEl, thoughts.length === 0);

  for (const thought of thoughts) {
    const article = document.createElement("article");
    article.className = "thought";
    article.tabIndex = 0;

    const top = document.createElement("div");
    top.className = "thought-top";
    const title = document.createElement("h3");
    title.textContent = thought.title;
    top.append(title);
    if (thought.thought_type) {
      const type = document.createElement("span");
      type.className = "type";
      type.textContent = thought.thought_type;
      top.append(type);
    }
    article.append(top);

    if (thought.note_markdown) {
      const note = document.createElement("p");
      note.className = "note";
      note.textContent = thought.note_markdown;
      article.append(note);
    }

    if (Array.isArray(thought.tags) && thought.tags.length) {
      const tags = document.createElement("div");
      tags.className = "tags";
      for (const tag of thought.tags) {
        const pill = document.createElement("span");
        pill.className = "tag";
        pill.textContent = `#${tag}`;
        tags.append(pill);
      }
      article.append(tags);
    }

    const meta = document.createElement("p");
    meta.className = "meta";
    meta.textContent = formatTime(thought.updated_at);
    article.append(meta);

    const toggle = () => article.classList.toggle("expanded");
    article.addEventListener("click", toggle);
    article.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        toggle();
      }
    });

    thoughtsEl.append(article);
  }
}

async function loadThoughts() {
  try {
    const res = await api("/api/thoughts");
    const thoughts = await res.json();
    setError(listError, "");
    renderThoughts(thoughts);
  } catch (err) {
    if (err.unauthorized) {
      showLogin();
      return;
    }
    setError(listError, err.message || "Could not load thoughts.");
  }
}

async function enterApp() {
  showApp();
  startEvents();
  await loadThoughts();
}

loginForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  const button = loginForm.querySelector("button[type=submit]");
  button.disabled = true;
  setError(loginError, "");
  try {
    await api("/api/auth", {
      method: "POST",
      body: JSON.stringify({ password: $("password").value }),
    });
    $("password").value = "";
    await enterApp();
  } catch (err) {
    setError(
      loginError,
      err.unauthorized ? "Wrong password." : err.message || "Sign in failed.",
    );
  } finally {
    button.disabled = false;
  }
});

newThoughtForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  const button = newThoughtForm.querySelector("button[type=submit]");
  const title = $("title").value.trim();
  if (!title) {
    setError(formError, "A title is required.");
    return;
  }
  const tags = $("tags")
    .value.split(",")
    .map((tag) => tag.trim())
    .filter(Boolean);
  button.disabled = true;
  setError(formError, "");
  try {
    await api("/api/thoughts", {
      method: "POST",
      body: JSON.stringify({
        title,
        note_markdown: $("note").value,
        tags,
      }),
    });
    newThoughtForm.reset();
    await loadThoughts();
  } catch (err) {
    if (err.unauthorized) {
      showLogin();
      return;
    }
    setError(formError, err.message || "Could not save the thought.");
  } finally {
    button.disabled = false;
  }
});

refreshBtn.addEventListener("click", () => {
  loadThoughts().catch(() => {});
});

logoutBtn.addEventListener("click", async () => {
  try {
    await api("/api/auth/logout", { method: "POST" });
  } catch (_) {
    /* clear local view regardless */
  }
  showLogin();
});

// Boot: paired links land here with a cookie; otherwise show sign-in.
loadThoughts()
  .then(() => {
    showApp();
    startEvents();
  })
  .catch(() => {});

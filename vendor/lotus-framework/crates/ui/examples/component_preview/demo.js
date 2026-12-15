// Winit owns the window and its input loop. Each live example gets a small
// document of its own. All windows share one compiled WebAssembly module.
const values = new Map();
let returnItem = null;
const readState = (id) => JSON.parse(values.get(id) || "{}");
const captureTheme = themes.find((t) => t.name === report.theme);
let activeTheme = captureTheme;
const themePicker = document.createElement("select");
themePicker.setAttribute("aria-label", "Live theme");
for (const theme of themes) themePicker.add(new Option(theme.name, theme.name));
themePicker.value = report.theme;
const themeBar = $(".meta");
themeBar.innerHTML = "<i></i><strong></strong><span></span>";
themeBar.querySelector("i").after(themePicker);
function useTheme(name) {
  activeTheme = themes.find((t) => t.name === name);
  themePicker.value = name;
  syncTheme();
}
function syncTheme() {
  const captures = !web || compare || !!filter.value;
  const theme = captures && !dialog.open ? captureTheme : activeTheme;
  document.documentElement.style.setProperty("--accent", theme.accent);
  document.documentElement.style.setProperty("--ink", theme.ink);
  themePicker.hidden = captures;
  themeBar.querySelector("strong").hidden = !captures;
  themeBar.querySelector("strong").textContent = report.theme;
  themeBar.querySelector("span").textContent = captures ? "Native captures" : "Live preview";
}
themePicker.onchange = () => {
  useTheme(themePicker.value);
  const top = scrollY;
  render();
  window.scrollTo(0, top);
};
function showTokens() {
  const tokensPanel = document.createElement("section");
  tokensPanel.className = "tokens";
  const palette = web ? activeTheme : captureTheme;
  const colors = [
    ["Canvas", palette.canvas],
    ["Text", palette.ink],
    ["Accent", palette.accent],
  ];
  tokensPanel.innerHTML = `<div><h2>Colour</h2>${colors
    .map(
      ([name, color]) =>
        `<div><i style="background:${color}"></i>${name}<span>#${color
          .match(/\d+/g)
          .map((n) => Number(n).toString(16).padStart(2, "0"))
          .join("")
          .toUpperCase()}</span></div>`,
    )
    .join("")}</div>`;
  for (const [group, roles] of Object.entries(tokens)) {
    const cells = Object.entries(roles)
      .sort((a, b) => a[1] - b[1])
      .map(
        ([name, size]) =>
          `<div><i class="${group}" style="--size:${size}px"></i>${name}<span>${size} DIP</span></div>`,
      )
      .join("");
    tokensPanel.insertAdjacentHTML("beforeend", `<div><h2>${group}</h2>${cells}</div>`);
  }
  $("#results").prepend(tokensPanel);
}
const live = web
  ? new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.src = "module.js";
      script.onerror = () => reject(new Error("Missing module.js"));
      script.onload = () => {
        const bytes = Uint8Array.from(window.lotusBytes, (c) => c.charCodeAt(0));
        delete window.lotusBytes;
        WebAssembly.compile(bytes).then(resolve, reject);
      };
      document.head.append(script);
    })
  : null;
const sizes = new ResizeObserver((entries) => {
  for (const { target, contentRect } of entries)
    target.style.setProperty(
      "--scale",
      Math.min(1, contentRect.width / parseFloat(target.style.getPropertyValue("--w"))),
    );
});
function stop(frame) {
  sizes.unobserve(frame);
  frame.replaceChildren();
}
function start(host) {
  if (!host.isConnected || host.firstChild) return;
  const frame = document.createElement("iframe");
  const id = host.dataset.demo;
  frame.title = host.dataset.title;
  frame.srcdoc = `<!doctype html><style>html,body{width:100%;height:100%;margin:0;overflow:hidden}canvas{outline:none}</style>
    <body><script src="lotus.js"><\/script><script>
      function lotus_event(value){frameElement?.save(value)}
      addEventListener("keydown",e=>{if(e.key==="Escape")frameElement?.escape()},true);
      frameElement?.boot(module=>wasm_bindgen.initSync({module:structuredClone(module)}),wasm_bindgen)
    <\/script>`;
  frame.escape = () => {
    if (dialog.open) dialog.close();
    else {
      values.delete(id);
      stop(host);
      start(host);
    }
  };
  frame.save = (value) => {
    if (!frame.isConnected) return;
    const state = { ...readState(id), ...JSON.parse(value) };
    values.set(id, JSON.stringify(state));
    const inspector = host.closest(".inspector");
    for (const input of inspector?.querySelectorAll("[data-property]") || []) {
      const key = input.dataset.property;
      if (state[key] != null && document.activeElement !== input) input.value = state[key];
    }
    const example = host.closest(".inspector")?.querySelector("[data-example]");
    if (example) example.selectedIndex = Number(state.selected);
  };
  frame.boot = async (init, app) => {
    try {
      const module = await live;
      if (!frame.isConnected) return;
      init(module);
      app.mount(id, activeTheme.name, host.dataset.state, values.get(id) || "{}");
      frame.dataset.ready = "true";
    } catch (error) {
      if (!frame.isConnected) return;
      console.error("Iced preview failed", id, error);
      host.textContent = "Preview unavailable";
    }
  };
  host.append(frame);
  sizes.observe(host);
}
const observer = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    if (isIntersecting) start(target);
    else if (!target.contains(document.activeElement)) stop(target);
  }
});
function bindDemo(host) {
  observer.observe(host);
}
function setupDemos() {
  observer.disconnect();
  sizes.disconnect();
  document.querySelectorAll("#results .demo").forEach(bindDemo);
}
function surface(item, mode) {
  const width = item.logical_width,
    height = item.logical_height;
  return `<div class="demo" data-title="${label(item)}" data-demo="${item.component}" data-state="${mode}" style="--ratio:${width}/${height};--w:${width}px;--h:${height}px"></div>`;
}
// The host stores only edited values. Rust supplies the fixture defaults.
function addProperties(pane, item, id, demo) {
  const state = readState(id);
  function field(title, input) {
    const label = document.createElement("label");
    label.textContent = title;
    label.append(input);
    pane.append(label);
  }
  const picker = themePicker.cloneNode(true);
  picker.hidden = false;
  picker.value = activeTheme.name;
  picker.dataset.theme = "";
  picker.onchange = () => {
    useTheme(picker.value);
    inspect(item);
  };
  field("Theme", picker);

  function property(title, key, fallback, options) {
    const input = document.createElement(options ? "select" : "input");
    input.dataset.property = key;
    if (options) {
      options.forEach((name, index) =>
        input.add(new Option(name, key === "choice" ? index : name)),
      );
    } else if (key === "value") {
      input.type = "number";
      input.min = 0;
      input.max = 100;
    } else {
      input.type = "text";
      input.maxLength = 80;
    }
    input.value = state[key] ?? fallback;
    const update = () => {
      if (!demo.isConnected) return;
      const saved = readState(id);
      if (String(saved[key] ?? fallback) === input.value) return;
      saved[key] = key === "choice" ? input.selectedIndex : input.value;
      if (key === "value") {
        saved.value = Math.max(0, Math.min(100, Number(input.value)));
        input.value = saved.value;
      }
      saved.saved = false;
      values.set(id, JSON.stringify(saved));
      stop(demo);
      start(demo);
    };
    if (options || key === "value") input.onchange = update;
    else {
      let timer;
      input.oninput = () => {
        clearTimeout(timer);
        timer = setTimeout(update, 220);
      };
      input.onchange = () => {
        clearTimeout(timer);
        update();
      };
    }
    field(title, input);
  }

  const buttonLabels = {
    "primary-button": "Apply",
    "text-button": "Check for updates",
    "destructive-button": "Hide task",
    "labeled-button": "Edit layout",
    "busy-action": "Import",
  };
  if (buttonLabels[id]) {
    property("Label", "label", buttonLabels[id]);
    property("Height", "height", "Regular", ["Compact", "Regular", "Large"]);
    property("Width", "width", "Fit", ["Fit", "Row", "Fill"]);
  }
  const fields = {
    "search-field": "",
    "text-field": "Studio",
    "number-field": "40",
    "table-field": "12500",
    "percentage-field": "80",
    "time-field": "1:30",
    "amount-fields": "40",
    "searchable-list": "",
    "searchable-list-compact": "",
    "search-and-choices": "",
    "narrow-search": "",
    "catalogue-tools": "",
    "digest-settings": "alex@example.com",
  };
  if (Object.hasOwn(fields, id))
    property(id === "digest-settings" ? "Address" : "Text", "text", fields[id]);
  if (id === "amount-fields") property("Balance", "balance", "10000000");
  if (["range", "progress", "opacity-draft"].includes(id))
    property("Value (%)", "value", id === "opacity-draft" ? 52 : 40);
  const tabs = {
    segmented: ["All", "Nearby"],
    "tracked-segments": ["All", "Nearby"],
    "page-navigation": ["Checklist", "Events"],
    "field-tools": ["Studios", "Resources"],
    "search-and-choices": ["Sets", "Accessories", "Saved"],
    "narrow-search": ["Sets", "Accessories", "Saved"],
    "catalogue-tools": ["Closest", "Ready", "Browse"],
    "digest-settings": ["Daily", "Weekly", "Monthly"],
  };
  if (tabs[id])
    property(
      id === "digest-settings" ? "Frequency" : "Selection",
      "choice",
      id === "digest-settings" ? 1 : 0,
      tabs[id],
    );

  const related = {
    Button: "digest-settings",
    Switch: "digest-settings",
    Input: "digest-settings",
    "Segmented control": "search-and-choices",
    "Icon button": "field-tools",
    "Progress row": "searchable-list",
    "Search toolbar": "searchable-list",
    Range: "opacity-draft",
  }[label(item)];
  const example = all.find((it) => it.component === related);
  const destination = returnItem || example;
  if (destination) {
    const button = document.createElement("button");
    button.className = "context-link";
    button.textContent = (returnItem ? "Back to " : "See in ") + label(destination).toLowerCase();
    button.onclick = () => {
      returnItem = returnItem ? null : item;
      $("#detail").textContent = label(destination);
      inspect(destination);
      dialog.scrollTop = 0;
    };
    pane.append(button);
  }
}

function inspect(item) {
  const host = $("#images");
  if (!web) {
    host.innerHTML = states(item);
    return;
  }
  const previous = host.querySelector(".demo");
  if (previous) stop(previous);
  syncTheme();
  const controls = card(item, true);
  host.innerHTML = `<div class="inspector">${controls}</div><details class="captures" ${web ? "" : "open"}><summary>Native captures &middot; ${report.theme} &middot; ${item.images.length}</summary>${states(item)}</details>`;
  const tile = host.querySelector(".tile");
  const pane = tile.querySelector(".tile-footer");
  pane.querySelector(".label").remove();
  pane.insertAdjacentHTML("afterbegin", "<b>Properties</b>");
  for (const select of pane.querySelectorAll("select")) {
    const field = document.createElement("label");
    field.textContent = select.hasAttribute("data-mode") ? "State" : "Variant";
    select.before(field);
    field.append(select);
  }
  const demo = tile.querySelector(".demo");
  if (!demo) {
    pane.hidden = true;
    return;
  }
  const id = demo.dataset.demo;
  addProperties(pane, item, id, demo);
  const composition = parts[id] ?? parts[item.component];

  if (
    item.title === "Button" &&
    !["toggle-button", "artwork-action"].includes(id) &&
    pane.querySelector("[data-mode]")
  ) {
    const enabled = readState(id).icon ?? id === "labeled-button";
    pane.insertAdjacentHTML(
      "beforeend",
      `<label>Leading icon<select data-icon-option><option>None</option><option ${enabled ? "selected" : ""}>Edit</option></select></label>`,
    );
  }
  const examples =
    {
      "reminder-grid": ["Compact", "With names"],
      "studio-schedule": ["Upcoming", "Empty"],
      "studio-dock": ["Home", "Schedule"],
      "about-credits": ["Collapsed", "Expanded"],
      "update-retry": ["Interrupted", "Restart blocked"],
      "restore-wizard": ["Keep layout", "Replace layout"],
      "switch-row": ["Off", "On"],
      "control-switch": ["Off", "On"],
      "preference-switch": ["Off", "On"],
      "labeled-switch": ["Off", "On"],
      "studio-task": ["Ready", "Blocked"],
      "progress-feedback": ["Pickup", "Complete"],
      "menu-option": ["Unchecked", "Checked"],
      "picker-trigger": ["Closed", "Open"],
      "bell-icon": ["Off", "On"],
      "studio-agenda": ["Off", "On"],
      "toggle-button": ["Off", "On"],
      "command-group": ["Ready", "Saving"],
      "digest-settings": ["Off", "On"],
    }[id] ??
    (variantsOf(item)
      .find((v) => v.component === id)
      ?.images.some((i) => i.state === "selected") &&
    ![
      "segmented",
      "tracked-segments",
      "page-navigation",
      "field-tools",
      "search-and-choices",
      "narrow-search",
      "opacity-draft",
      "digest-settings",
    ].includes(id)
      ? ["Normal", "Selected"]
      : null);
  if (examples) {
    const state = readState(id);
    pane.insertAdjacentHTML(
      "beforeend",
      `<label>${id === "digest-settings" ? "Mentions" : "Example"}<select data-example>${examples.map((name) => "<option>" + name + "</option>").join("")}</select></label>`,
    );
    pane.querySelector("[data-example]").selectedIndex = Number(
      state.selected ?? id === "digest-settings",
    );
  }
  pane.insertAdjacentHTML(
    "beforeend",
    `<div class="dimensions">Canvas &nbsp; ${demo.style.getPropertyValue("--w").replace("px", "")} × ${demo.style.getPropertyValue("--h").replace("px", "")} DIP</div><button class="plain" data-reset>Reset</button>`,
  );
  if (composition)
    pane.insertAdjacentHTML("beforeend", `<div class="dimensions">${composition}</div>`);
  pane.querySelector("b").append(pane.querySelector("[data-reset]"));
  pane.querySelector("[data-reset]").onclick = () => {
    for (const variant of variantsOf(item)) values.delete(variant.component);
    (search.value.trim() ? searchSelections : selections).delete(item.component);
    inspect(item);
  };
  pane.onchange = (e) => {
    if (e.target.matches("[data-property],[data-theme]")) return;
    if (e.target.matches("[data-example],[data-icon-option]")) {
      const state = JSON.parse(values.get(id) || "{}");
      state.saved = false;
      state[e.target.hasAttribute("data-example") ? "selected" : "icon"] = !!e.target.selectedIndex;
      values.set(id, JSON.stringify(state));
      stop(demo);
      start(demo);
      return;
    }
    const prop = e.target.hasAttribute("data-mode") ? "[data-mode]" : "[data-variant]";
    remember(tile, item);
    inspect(item);
    host.querySelector(prop)?.focus({ preventScroll: true });
  };
  start(demo);
}
function remember(tile, item) {
  (search.value.trim() ? searchSelections : selections).set(item.component, {
    id: tile.querySelector("[data-variant]")?.value || item.component,
    mode: tile.querySelector("[data-mode]")?.value,
  });
}

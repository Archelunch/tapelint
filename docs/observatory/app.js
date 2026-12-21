"use strict";

const patterns = {
  preserved: ["P", "Preserved"], alphabetical: ["A", "Alphabetical"],
  required_order: ["R", "Required"], mixed: ["M", "Mixed"], incomplete: ["?", "Incomplete"],
};
const statusText = {
  complete: "Complete", incomplete: "Incomplete", expired: "Prices expired",
  budget: "Budget skipped", halted: "Skipped after stop", unpriced: "Unknown cost",
  stopped: "Dispatch stopped", overrun: "Reserve exceeded", error: "Result unknown",
};

const byId = id => document.getElementById(id);
function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
}
const snapshots = JSON.parse(byId("history").textContent);
const demo = snapshots.length === 0;
const fixture = demo ? JSON.parse(byId("synthetic").textContent) : null;
byId("demo-note").hidden = byId("reproduce").hidden = !demo;
byId("demo-note").querySelector("a").onclick = () => { byId("reproduce").open = true; };
const week = 7 * 86400000;
const day = t => new Date(t).toISOString().slice(0, 10);
const monday = date => Date.parse(date) - ((new Date(date).getUTCDay() + 6) % 7) * 86400000;
const id = row => [row.model, row.provider, row.expected_provider, row.effort].join("|");
const series = new Map((demo ? fixture.weeks : snapshots).map(s => [
  monday(s.date), {date: s.date, reverse: s.reverse, routes: new Map(s.routes.map(row => [id(row), row]))},
]));
const dates = [...series.keys()].reverse();
const earliest = dates.at(-1);
const latest = dates[0];
byId("source").textContent = demo ? "Synthetic examples · No live measurements" : "Last snapshot · " + series.get(latest).date + " UTC";
for (const t of dates) byId("week").add(new Option(day(t), String(t)));
const efforts = new Set();
for (const s of series.values()) for (const r of s.routes.values()) efforts.add(r.effort);
for (const effort of efforts) byId("effort").add(new Option(effort, effort));
for (const [key, [letter, label]] of Object.entries(patterns)) {
  byId("order").add(new Option(label, key));
  const item = element("span");
  item.append(element("b", letter, key), label);
  byId("legend").append(item);
}

function traceTasks(r, date) {
  const panel = byId("trace");
  const heading = element("h2", "Eight synthetic replies");
  heading.tabIndex = -1;
  panel.replaceChildren(
    heading,
    element("p", [date, r.model, r.provider, r.effort + " effort"].join(" · "), "caption"),
  );
  for (const t of r.tasks) {
    const status = !t.valid ? "Unusable" : !t.full ? "Wrong values" : "Values correct";
    const label = t.valid ? (t.exact ? "Declared order" : "Order changed") : "Length stop";
    const detail = element("details");
    const summary = element("summary");
    summary.append(element("strong", t.position + ". " + t.id),
      element("span", status, t.full ? "pass" : "fail"), element("span", label));
    const outcome = t.observed === null ? "No usable reply" : JSON.stringify(t.observed);
    detail.append(summary, element("p", "Expected in declared order"), element("code", JSON.stringify(t.expected)),
      element("p", "Observed in reply order"), element("code", outcome));
    if (t.copied_wrong) detail.append(element("p", "The subtraction and copy agree. One source value is wrong."));
    if (!t.valid) detail.append(element("p", t.symptom === "likely_exhaustion"
      ? "Empty text at the token limit. Likely exhaustion."
      : "Missing text at the token limit. Possible exhaustion."));
    panel.append(detail);
  }
  const files = element("details");
  files.append(element("summary", "Files and SHA-256 digests"),
    element("p", fixture.version + " · " + fixture.pack));
  for (const [file, hash] of [
    ["recipe.json", fixture.recipe_sha256],
    [r.files + ".plan.json", r.sha256.plan],
    [r.files + ".jsonl", r.sha256.records],
    [r.files + ".score.json", r.sha256.score],
  ]) files.append(element("p", file), element("code", hash));
  panel.append(files);
}

function measuredTasks(r, entry) {
  const panel = byId("trace");
  const heading = element("h2", "Public task checks");
  heading.tabIndex = -1;
  panel.replaceChildren(heading,
    element("p", [entry.date, r.model, r.provider, r.effort + " effort"].join(" · "), "caption"));
  if (!r.plan_sha256) {
    panel.append(element("p", "Only aggregate counts are available for this condition."));
    return;
  }
  const names = ["third", "last", "alphabetical", "required", "last-repeat", "third-repeat", "counter-third", "counter-first"];
  const rows = r.task_flags.map((bits, i) => [names[i], bits]);
  if (entry.reverse) rows.reverse();
  const list = element("ol");
  for (const [name, bits] of rows) {
    const state = !(bits & 1) ? "Unsent" : !(bits & 2) ? "Unverified" :
      !(bits & 4) ? (bits & 128 ? "Likely exhaustion" : bits & 256 ? "Possible exhaustion" : "Unusable") :
      [bits & 8 ? "Declared order" : "Order changed",
       bits & 32 ? "All correct" : bits & 16 ? "Only result confirmed" :
       bits & 64 ? "Copied wrong result" : "Wrong result"].join(" · ");
    list.append(element("li", name + " · " + state + (bits & 512 ? " · Unpriced" : "")));
  }
  const n = [...entry.routes.values()].indexOf(r) + 1;
  panel.append(list, element("p", "Rebuild the request plan offline from this checkout. Private replies are unavailable, so the verdicts cannot be rescored."),
    element("code", "python3 -I scripts/monitor.py --verify-plan " + entry.date + "/" + n),
    element("p", "Plan SHA-256"), element("code", r.plan_sha256));
}

function inspect(button, route, t) {
  document.querySelector('.tile[aria-pressed="true"]')?.setAttribute("aria-pressed", "false");
  button.setAttribute("aria-pressed", "true");
  const r = series.get(t).routes.get(route);
  const previous = series.get(t - week)?.routes.get(route);
  const list = element("dl");
  const order = patterns[r.signature][1];
  const fields = {
    "Status": statusText[r.state], "Order": order,
    "Task sequence": series.get(t).reverse ? "Reverse" : "Forward",
    "Dispatched": r.state === "error" ? "Unknown" : r.sent + "/8",
    "Verified": r.verified + "/8", "Valid": r.valid + "/8",
    "Declared order": r.valid ? r.exact + "/" + r.valid : "—",
    "Correct result": r.valid ? r.correct + "/" + r.valid : "—",
    "All fields correct": r.valid ? r.full + "/" + r.valid : "—",
    "Copied wrong result": r.copied_wrong,
    "Likely exhaustion": r.exhausted, "Possible exhaustion": r.possible_exhaustion,
    [demo ? "Inference cost" : "Reported cost"]: demo ? "No calls" : r.state === "error" || r.unpriced ? "Unknown" : "$" + (r.cost_micros / 1e6).toFixed(6),
  };
  for (const [label, value] of Object.entries(fields)) list.append(element("dt", label), element("dd", value));
  const comparison = previous && previous.valid && r.valid
    ? "Prior week · " + patterns[previous.signature][1] + " · " + previous.full + "/" + previous.valid + " fully correct"
    : "No adjacent week with valid replies to compare.";
  const back = element("button", "Back to selected square", "back");
  back.onclick = () => button.focus();
  byId("inspect").replaceChildren(
    element("p", (demo ? "Example · " : "") + series.get(t).date + " UTC", "stamp"),
    element("h2", r.model), element("p", r.provider + " · " + r.effort + " effort · Expected " + r.expected_provider),
    list, element("p", comparison), back,
  );
  if (demo) traceTasks(r, series.get(t).date);
  else measuredTasks(r, series.get(t));
  if (demo || r.plan_sha256) {
    const view = element("button", demo ? "Inspect eight replies" : "Inspect task checks", "view");
    view.onclick = () => {
      const title = byId("trace").querySelector("h2");
      title.focus({preventScroll: true});
      title.scrollIntoView({block: "start"});
    };
    byId("inspect").insertBefore(view, back);
  }
}

function render() {
  const t = Number(byId("week").value);
  const snapshot = series.get(t);
  const needle = byId("search").value.trim().toLowerCase();
  const effort = byId("effort").value;
  const pattern = byId("order").value;
  const matches = [...snapshot.routes.values()].filter(r =>
    (!effort || r.effort === effort) && (!pattern || r.signature === pattern)
    && [r.model, r.provider, r.expected_provider].some(s => s.toLowerCase().includes(needle)));
  const total = field => matches.reduce((sum, r) => sum + r[field], 0);
  const stats = {
    "Conditions shown": matches.length + "/" + snapshot.routes.size,
    "Complete conditions": matches.length ? matches.filter(r => r.state === "complete").length + "/" + matches.length : "—",
    "Valid / planned": matches.length ? total("valid") + "/" + matches.length * 8 : "—",
    "All fields correct / valid": total("valid") ? total("full") + "/" + total("valid") : "—",
  };
  byId("summary").replaceChildren(...Object.entries(stats).map(([label, count]) => {
    const item = element("div");
    item.append(element("b", count), label);
    return item;
  }));
  const weeks = [];
  for (let n = t; n >= earliest && weeks.length < 8; n -= week) weeks.push(n);
  byId("range").textContent = "Select a square for details. Newest shown first, starting " + day(t) + ".";
  const header = element("tr");
  header.append(element("th", "Route · Effort"), ...weeks.map(w => element("th", day(w).slice(5))));
  byId("head").replaceChildren(header);
  const table = byId("matrix");
  table.replaceChildren();
  byId("empty").hidden = matches.length > 0;
  byId("inspect").hidden = !matches.length;
  byId("trace").hidden = !matches.length;
  for (const r of matches) {
    const tr = element("tr");
    const name = element("th", r.model);
    name.scope = "row";
    name.append(element("span", r.provider + " · " + r.effort, "sub"));
    tr.append(name);
    const route = id(r);
    for (const w of weeks) {
      const cell = element("td");
      const result = series.get(w)?.routes.get(route);
      if (result) {
        const [letter, label] = patterns[result.signature];
        const button = element("button", letter, "tile " + result.signature);
        button.title = [r.model, r.provider, r.effort, day(w), label, statusText[result.state]].join(" · ");
        button.setAttribute("aria-label", button.title);
        button.setAttribute("aria-pressed", "false");
        button.onclick = event => {
          inspect(button, route, w);
          if (event.isTrusted && matchMedia("(max-width: 1030px)").matches) {
            byId("inspect").querySelector(".back").focus({preventScroll: true});
            byId("inspect").scrollIntoView({block: "nearest"});
          }
        };
        cell.append(button);
      } else cell.append(element("span", "—", "gap"));
      tr.append(cell);
    }
    table.append(tr);
  }
  table.querySelector("button")?.click();
}
for (const control of document.querySelectorAll("input,select")) control.oninput = render;
byId("reset").onclick = () => {
  for (const control of document.querySelectorAll("input,select")) control.value = control.id === "week" ? latest : "";
  render();
};
render();

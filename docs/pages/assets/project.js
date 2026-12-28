(() => {
  "use strict";
  const get = name => document.getElementById("project-" + name);
  const tools = get("tools"), status = get("status"), version = get("version");
  const selected = () => tools.querySelector("input:checked");
  const editors = [...get("controls").querySelectorAll("[data-editor]")];
  const fields = editors.slice(0, 4).flatMap(panel => [...panel.querySelectorAll("input, textarea")]);

  function snapshot() {
    return Object.fromEntries(fields.map(field => [
      field.id.slice("project-".length), field.type === "checkbox" ? field.checked : field.type === "number" ? field.defaultValue : field.value,
    ]));
  }
  // Only a valid count or duration can reach a snapshot, even mid-edit.
  for (const field of [...fields, version]) {
    if (field.type !== "number") continue;
    field.onblur = () => {
      if (!field.validity.valid) field.value = field.defaultValue;
    };
  }
  get("sentence").value = "";
  const versions = [snapshot()];
  let pending = null;

  function report(state) {
    status.dataset.state = state;
    status.textContent = status.dataset[state];
  }

  function content() {
    if (selected().value === "history") return versions[Number(version.defaultValue) - 1];
    if (selected().value === "share") return get("share").checked ? versions.at(-1) : null;
    return pending || snapshot();
  }

  // A short swell of generated noise, created only after a playback gesture.
  const play = get("play");
  const playable = data => data?.audio && ["1", "2"].includes(data.length);
  let audio, sound;
  function stop() {
    if (!sound) return;
    sound.onended = null;
    sound.stop();
    sound.disconnect();
    sound = null;
    play.setAttribute("aria-pressed", "false");
    play.textContent = play.dataset.play;
  }
  play.onclick = () => {
    if (sound) return stop();
    const data = content();
    if (!playable(data)) return;
    try {
      audio ??= new AudioContext();
      const clip = audio.createBuffer(1, audio.sampleRate * Number(data.length), audio.sampleRate);
      const samples = clip.getChannelData(0);
      let noise = 0;
      for (let i = 0; i < samples.length; i++) {
        noise = 0.96 * noise + 0.04 * (Math.random() * 2 - 1);
        samples[i] = noise * Math.sin(Math.PI * i / samples.length) * Number(data.level) / 100;
      }
      sound = audio.createBufferSource();
      sound.buffer = clip;
      sound.connect(audio.destination);
      sound.onended = stop;
      sound.start();
      play.setAttribute("aria-pressed", "true");
      play.textContent = play.dataset.stop;
    } catch {
      sound = null;
      play.textContent = play.dataset.unavailable;
    }
  };

  function render() {
    stop();
    for (const editor of editors) editor.hidden = editor.dataset.editor !== selected().value;
    for (const field of fields) {
      const kind = field.closest("[data-editor]").dataset.editor;
      field.disabled = !!pending || (kind !== "text" && field !== get(kind) && !get(kind).checked);
    }
    const editing = ["text", "table", "image", "audio"].includes(selected().value);
    get("save").hidden = get("interrupt").hidden = !editing || !!pending;
    get("resume").hidden = !pending;
    get("restore").disabled = !!pending;
    get("draft").hidden = !editing;
    get("guest").hidden = selected().value !== "share";

    const data = content();
    get("preview").hidden = !data;
    get("private").hidden = !!data;
    if (!data) {
      get("sentence-text").textContent = "";
      return;
    }
    const slide = selected().value === "slides" && get("slide").querySelector("input:checked").value;
    const title = get("name");
    title.textContent = slide === "2" ? title.dataset.results : title.dataset.name;
    for (const key of ["opening", "closing"]) {
      const line = get(key + "-text");
      line.textContent = data[key];
      line.hidden = slide === "2";
    }
    get("sentence-text").textContent = data.sentence;
    get("sentence-text").hidden = !data.sentence || slide === "2";
    get("empty").hidden = slide !== "2" || data.table || data.image;
    get("photo").hidden = !data.image;
    get("picture").dataset.mono = data.mono;
    get("picture").dataset.zoom = data.zoom;
    get("counts").hidden = !data.table || slide === "1";
    get("count-a").textContent = data.bottles;
    get("count-b").textContent = data.bags;
    const total = Number(data.bottles) + Number(data.bags);
    get("total").textContent = total;
    get("sum").hidden = !data.table;
    get("sum").value = data.bottles + " + " + data.bags + " = " + total;
    const chart = get("chart-view");
    chart.hidden = get("counts").hidden || !data.chart;
    const [a, b] = chart.querySelectorAll("meter");
    a.value = data.bottles;
    b.value = data.bags;
    get("audio-view").hidden = !data.audio;
    play.disabled = !playable(data);
    play.textContent = play.disabled ? play.dataset.unavailable : play.dataset.play;
    get("duration").textContent = data.length;
    get("volume").textContent = data.level;
  }

  function save(data, state) {
    versions.push(data);
    version.max = versions.length;
    get("revision").textContent = versions.length;
    pending = null;
    report(state);
    render();
  }

  for (const field of [...fields, version]) field.oninput = () => {
    if (field.type === "number") {
      if (!field.reportValidity()) return;
      field.defaultValue = String(field.valueAsNumber);
    }
    if (field !== version) report("edited");
    render();
  };
  for (const field of [tools, get("slide"), get("share")]) field.onchange = render;
  get("save").onclick = () => save(snapshot(), "saved");
  get("interrupt").onclick = () => {
    pending = snapshot();
    report("interrupted");
    render();
    get("resume").focus();
  };
  get("resume").onclick = () => {
    if (pending) save(pending, "saved");
    selected().focus();
  };
  get("restore").onclick = () => {
    if (pending) return;
    const prior = versions[Number(version.defaultValue) - 1];
    for (const field of fields) {
      const key = field.id.slice("project-".length);
      if (field.type === "checkbox") field.checked = prior[key];
      else {
        field.value = prior[key];
        if (field.type === "number") field.defaultValue = prior[key];
      }
    }
    tools.querySelector('input[value="text"]').checked = true;
    save(snapshot(), "restored");
    selected().focus();
  };
  get("share").checked = false;
  render();
  get("controls").hidden = false;
})();

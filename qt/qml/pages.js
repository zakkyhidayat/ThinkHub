.pragma library

// Turns the backend snapshot into plain-language sections for each page.
// Missing readings are reported as "not detected", never guessed.

const NA = "Not detected on this laptop"

function at(root, path) {
    let value = root
    for (const part of path.split("/")) {
        if (value === null || value === undefined)
            return undefined
        value = value[part]
    }
    return value
}

function list(root, path) {
    const v = at(root, path)
    return (v === null || v === undefined || typeof v !== "object" || v.length === undefined) ? [] : Array.from(v)
}

function has(v) {
    return v !== null && v !== undefined && v !== ""
}

function text(v) {
    if (!has(v))
        return NA
    if (typeof v === "boolean")
        return v ? "Yes" : "No"
    if (typeof v === "object")
        return JSON.stringify(v)
    return String(v)
}

function measure(v, suffix) {
    if (typeof v !== "number")
        return NA
    return (Number.isInteger(v) ? String(v) : v.toFixed(1)) + suffix
}

function gib(v) {
    return typeof v === "number" ? (v / 1073741824).toFixed(1) + " GiB" : NA
}

// A row may carry a change descriptor (see choice()); the UI then shows a dropdown instead of text.
function row(name, value, help, change) {
    return change ? [name, value, help || "", change] : [name, value, help || ""]
}

// Builds a dropdown for a setting. `options` are {label, value}; `index` is the current choice.
function choice(kind, title, options, index, extra) {
    const change = { kind: kind, title: title, labels: options.map(o => o.label), values: options.map(o => o.value), index: index }
    return Object.assign(change, extra || {})
}

// What the user will change, shown before anything is applied.
function changeFor(change, index) {
    const newLabel = change.labels[index]
    const hardware = change.kind === "charge_limit" || change.kind === "charge_mode" || change.kind === "performance"
    const value = change.values[index]
    let args
    if (change.kind === "charge_limit")
        args = ["apply", JSON.stringify({ kind: "battery_thresholds", battery: change.battery, start: value.start, end: value.end })]
    else if (change.kind === "charge_mode")
        args = ["apply", JSON.stringify({ kind: "battery_charge_mode", battery: change.battery, mode: value })]
    else if (change.kind === "performance")
        args = ["power", "set", value]
    else if (change.kind === "pref_profile")
        args = ["settings", "save", JSON.stringify(Object.assign({}, change.prefs, { schema_version: 1, power_profile: value }))]
    else if (change.kind === "pref_limit") {
        const thresholds = Object.assign({}, change.prefs.battery_thresholds || {})
        if (value === null)
            delete thresholds[change.battery]
        else
            thresholds[change.battery] = { start: value.start, end: value.end }
        args = ["settings", "save", JSON.stringify(Object.assign({}, change.prefs, { schema_version: 1, battery_thresholds: thresholds }))]
    }
    return {
        args: args,
        hardware: hardware,
        summary: change.title + ": " + change.labels[change.index] + " → " + newLabel
    }
}

// Start (resume) and stop thresholds as two sliders in 5% steps. Stop 100% with start 0 means no limit.
function rangeSlider(b) {
    if (typeof b.charge_start_percent !== "number" || typeof b.charge_end_percent !== "number")
        return null
    return { kind: "charge_range", title: "Charge limit for " + b.id, battery: b.id, start: b.charge_start_percent, end: b.charge_end_percent }
}

function rangeFor(change, start, end) {
    return {
        args: ["apply", JSON.stringify({ kind: "battery_thresholds", battery: change.battery, start: start, end: end })],
        hardware: true,
        summary: change.title + ": start below " + change.start + "%, stop at " + change.end + "% → start below " + start + "%, stop at " + end + "%"
    }
}

function chargeModeChoice(b) {
    const available = list(b, "charge_modes/available")
    if (available.indexOf("auto") < 0 || available.indexOf("inhibit-charge") < 0)
        return null
    const options = [{ label: "Normal", value: "auto" }, { label: "Paused while plugged in", value: "inhibit-charge" }]
    const active = at(b, "charge_modes/active")
    return choice("charge_mode", "Charging mode for " + b.id, options, active === "inhibit-charge" ? 1 : 0, { battery: b.id })
}

function section(title, description, rows, note) {
    return { title: title, description: description || "", rows: rows, note: note || "" }
}

// Friendly names for the technical identifiers the backend reports.
const modeNames = { "power-saver": "Power saver", "balanced": "Balanced", "performance": "Performance" }
const chargeModes = {
    "auto": "Normal",
    "inhibit-charge": "Paused while plugged in",
    "force-discharge": "Using battery power"
}
const toolNames = {
    "tlp.service": "TLP (battery saving tool)",
    "power-profiles-daemon.service": "Power Profiles service (used by ThinkHub)",
    "tuned.service": "tuned (performance tool)",
    "thinkfan.service": "thinkfan (fan control tool)",
    "fancontrol.service": "fancontrol (fan control tool)",
    "auto-cpufreq.service": "auto-cpufreq (CPU power tool)",
    "vantaged.service": "Lenovo Vantage (Linux service)",
    "nbfc_service.service": "NBFC (fan control tool)"
}
const featureNames = {
    "battery-thresholds": "Battery charge limits",
    "battery-charge-mode": "Pause charging",
    "brightness": "Screen or keyboard brightness",
    "platform-profile": "Performance mode",
    "manual-fan-control": "Manual fan control",
    "fan-auto": "Automatic fan control"
}
const featureHelp = {
    "battery-thresholds": "Lets you limit how far the battery charges, which slows wear.",
    "battery-charge-mode": "Lets you pause charging while the charger is connected.",
    "brightness": "Lets you adjust screen or keyboard brightness.",
    "platform-profile": "Lets you choose a performance mode.",
    "manual-fan-control": "Not offered yet. It needs more safety testing first.",
    "fan-auto": "Lets the laptop's own firmware manage the fan again."
}

function modeName(id) {
    return has(id) ? (modeNames[id] || id) : NA
}

function featureKey(id) {
    return String(id || "").split(":")[0]
}

function cpuTemp(s) {
    const sensors = list(s, "hardware/sensors")
    const pkg = sensors.find(x => x.driver === "coretemp" && String(x.label).startsWith("Package"))
        || sensors.find(x => x.label === "CPU")
    return pkg && typeof pkg.value === "number" ? pkg.value : undefined
}

function fanSpeeds(s) {
    return list(s, "hardware/sensors")
        .filter(x => x.unit === "RPM" && typeof x.value === "number")
        .map(x => Math.round(x.value) + " RPM")
}

function externalPower(s) {
    return list(s, "hardware/power_sources").some(x => x.online === true)
}

function lowestHealth(s) {
    const values = list(s, "hardware/batteries")
        .filter(b => b.present === true && typeof b.health_percent === "number")
        .map(b => b.health_percent)
    return values.length ? Math.min(...values) : undefined
}

// One-sentence status for the Home page banner.
function summary(s) {
    if (!s || s.hardware === undefined)
        return null
    const bat = at(s, "hardware/battery_overview/percent")
    const cpu = cpuTemp(s)
    const health = lowestHealth(s)
    const external = externalPower(s)

    if (typeof cpu === "number" && cpu >= 90)
        return { type: "error", text: "The processor is very hot (" + Math.round(cpu) + " °C). Make sure the air vents are clear and the laptop is on a hard surface." }
    if (typeof bat === "number" && bat <= 15 && !external)
        return { type: "error", text: "The battery is low (" + Math.round(bat) + "%). Connect the charger." }

    const warnings = []
    if (typeof health === "number" && health < 80)
        warnings.push("the battery holds less charge than when it was new (" + Math.round(health) + "% of original)")
    if (typeof cpu === "number" && cpu >= 80)
        warnings.push("the processor is warm (" + Math.round(cpu) + " °C), which is normal under heavy work")
    if (warnings.length)
        return { type: "warning", text: "Your ThinkPad is working, but " + warnings.join(", and ") + "." }

    const parts = []
    parts.push(typeof bat === "number" ? "battery " + Math.round(bat) + "%" : "battery level unknown")
    parts.push(external ? "charging from power" : "running on battery")
    if (typeof cpu === "number")
        parts.push("processor at " + Math.round(cpu) + " °C")
    return { type: "positive", text: "Everything looks normal: " + parts.join(", ") + "." }
}

function home(s) {
    const fans = fanSpeeds(s)
    return [section("Right now", "A quick look at your ThinkPad's current state.", [
        row("Battery charge", measure(at(s, "hardware/battery_overview/percent"), "%"), "How full the battery is at this moment."),
        row("Power source", externalPower(s) ? "Charger connected" : "Running on battery", "Whether the charger is plugged in."),
        row("Performance mode", modeName(at(s, "power/state/active")), "The balance between speed and power use. Change it in your system's power settings."),
        row("Processor temperature", measure(cpuTemp(s), " °C"), "A typical range is about 40–70 °C. Higher readings are normal under heavy load."),
        row("Cooling fan", fans.length ? fans.join(", ") : NA, "0 RPM means the fan is off, which is normal when the laptop is cool.")
    ], "ThinkHub only shows information. To change settings, use the GTK app or the command line.")]
}

function batteries(s) {
    const found = list(s, "hardware/batteries")
    if (!found.length)
        return [section("Battery", "", [], "No battery was detected on this laptop.")]
    return found.map((b, i) => {
        const title = found.length > 1 ? "Battery " + (i + 1) : "Battery"
        if (b.present !== true)
            return section(title, "", [], "This battery is not inserted.")
        const start = b.charge_start_percent
        const end = b.charge_end_percent
        let limit = NA
        if (typeof start === "number" && typeof end === "number") {
            if (end >= 100 && start <= 0)
                limit = "No limit: charges fully"
            else if (start <= 0)
                limit = "Charging stops at " + end + "%"
            else
                limit = "Charging stops at " + end + "% and resumes below " + start + "%"
        }
        const mode = at(b, "charge_modes/active")
        const status = String(b.status || "").toLowerCase()
        const state = status === "charging" ? "charging" : status === "discharging" ? "on battery"
            : status === "full" ? "full" : status === "not charging" ? "not charging" : text(b.status)
        return section(title, "", [
            row("Charge", measure(b.percent, "%") + " · " + state, "How full it is now and whether it is charging."),
            row("Health", measure(b.health_percent, "% of original"), "How much charge it can hold compared with when it was new. Below 80% means it is wearing out."),
            row("Capacity", measure(b.energy_full_wh, " Wh") + " now, " + measure(b.energy_design_wh, " Wh") + " when new", "The maximum charge the battery can hold."),
            row("Charge cycles", typeof b.cycles === "number" ? String(b.cycles) : NA, "How many full charges it has been through. Many batteries are rated for around 1000."),
            row("Charge limit", limit, "Charging starts below the first value and stops at the second. Drag a slider, then confirm. Lower values reduce wear.", rangeSlider(b)),
            row("Charging mode", has(mode) ? (chargeModes[mode] || mode) : NA, "Normal charges as usual. Paused stops charging while the charger is connected.", chargeModeChoice(b))
        ])
    })
}

function profileChoice(s) {
    const ids = list(s, "power/state/profiles").map(p => p.id)
    if (ids.length < 2)
        return null
    const options = ids.map(id => ({ label: modeName(id), value: id }))
    return choice("performance", "Performance mode", options, Math.max(0, ids.indexOf(at(s, "power/state/active"))))
}

function power(s) {
    const profiles = list(s, "power/state/profiles").map(p => modeName(p.id))
    const holds = list(s, "power/state/holds")
    const sensors = list(s, "hardware/sensors").filter(x =>
        !(x.driver === "thinkpad" && String(x.label).startsWith("temp") && x.value === 0))

    const readings = sensors.filter(x => x.unit !== "RPM").map(x => {
        let name = x.driver + " · " + x.label
        if (x.driver === "coretemp" && String(x.label).startsWith("Package"))
            name = "Processor (overall)"
        else if (x.driver === "coretemp" && /Core \d+/.test(x.label))
            name = "Processor core " + (Number(x.label.match(/\d+/)[0]) + 1)
        else if (x.driver === "nvme")
            name = "SSD (storage)"
        else if (x.driver === "iwlwifi_1")
            name = "Wi-Fi card"
        else if (x.driver === "acpitz")
            name = "Motherboard"
        else if (x.driver === "thinkpad" && x.label === "CPU")
            name = "Processor (ThinkPad sensor)"
        else if (x.driver === "thinkpad" && /^temp\d+$/.test(x.label))
            name = "ThinkPad temperature sensor " + x.label.slice(4)
        return row(name, measure(x.value, " " + x.unit), "")
    })
    const fans = sensors.filter(x => x.unit === "RPM").map(x => row("Cooling fan", measure(x.value, " RPM"), "0 RPM means the fan is off."))

    const toolState = { "active": "Running", "not-installed": "Not installed" }
    const tools = list(s, "controllers").map(c => row(toolNames[c.unit] || c.unit, toolState[c.state] || "Not running", ""))

    return [
        section("Performance mode", "Controls how hard the processor works. Balanced suits everyday use.", [
            row("Current mode", modeName(at(s, "power/state/active")), "Choose a mode from the list. It applies right away.", profileChoice(s)),
            row("Mode changes", holds.length
                ? "Blocked by " + holds.map(h => h.reason || h.app_id || h.application || "a program").join(", ")
                : "Allowed", "A program can temporarily keep a specific mode.")
        ], list(s, "power/state/profiles").length ? "" : "The power profile service is not running, so modes cannot be changed."),
        section("Temperatures and fan", "Readings from sensors inside your ThinkPad.", readings.concat(fans),
                "ThinkHub only monitors these. Manual fan control is not offered yet."),
        section("Other power tools", "Tools such as TLP can also change power settings. Running several at once can cause conflicts.", tools,
                "If a tool is running, ThinkHub avoids changing the settings that tool manages.")
    ]
}

function screen(s) {
    const displays = list(s, "devices/displays").filter(d => d.connected === true)
    const screens = displays.map(d => {
        const modes = Array.from(d.supported_resolutions || [])
        const builtIn = String(d.connector).indexOf("eDP") >= 0
        return row(builtIn ? "Built-in screen" : "External screen",
                   modes.length ? modes.join(", ") : "Resolution not reported",
                   "Connector " + d.connector + ". Resolutions this screen supports.")
    })
    const session = at(s, "desktop/session_type")
    const sessionName = session === "wayland" ? "Wayland" : session === "x11" ? "X11" : text(session)
    return [
        section("Screens", "The screens connected to this laptop.", screens.length ? screens : [row("Screens", NA, "")],
                screens.length ? "" : "No connected screen was reported."),
        section("Desktop", "How your desktop draws the screen.", [
            row("Display system", sessionName, "The graphics system your desktop uses."),
            row("Desktop", text(at(s, "desktop/desktop")), "")
        ])
    ]
}

function kindName(k) {
    return ({ keyboard: "Keyboard", trackpoint: "TrackPoint (the red stick)", touchpad: "Touchpad", mouse: "Mouse" })[k] || text(k)
}

function input(s) {
    const devices = list(s, "devices/inputs")
    const known = devices.filter(d => d.kind !== "other")
    const rows = known.map(d => row(text(d.name), kindName(d.kind), "Detected by the system."))
    const features = at(s, "thinkpad_features") || {}
    if (has(features.palm_sensor))
        rows.push(row("Palm sensor", rawValue(features.palm_sensor), "Reported by the ThinkPad driver. Use it only as a reference until its meaning is verified."))
    if (has(features.double_tap))
        rows.push(row("Touchpad double-tap", rawValue(features.double_tap), "Reported by the ThinkPad driver. Use it only as a reference until its meaning is verified."))
    const others = devices.length - known.length
    if (others > 0)
        rows.push(row("Other devices", String(others), "Buttons, speakers and other built-in devices."))
    return [section("Keyboard, mouse and touchpad", "Input devices the system can see.", rows,
                    rows.length ? "" : "No input devices were reported.")]
}

function about(s) {
    return [
        section("This ThinkPad", "", [
            row("Model", text(at(s, "hardware/system/model")), ""),
            row("Manufacturer", text(at(s, "hardware/system/vendor")), ""),
            row("Machine type", text(at(s, "hardware/system/machine_type")), "Lenovo's internal model code, useful when asking for support.")
        ]),
        section("Software", "", [
            row("Operating system", text(at(s, "overview/os_name")), ""),
            row("Kernel", text(at(s, "overview/kernel")), "The core of Linux. Usually updated by your distribution.")
        ]),
        section("Hardware", "", [
            row("Processor", text(at(s, "overview/cpu_model")), ""),
            row("Memory", gib(at(s, "overview/memory_available_bytes")) + " free of " + gib(at(s, "overview/memory_total_bytes")), ""),
            row("Graphics", list(s, "overview/graphics").map(g => text(g.vendor) + " · " + text(g.driver)).join(", ") || NA,
                "The graphics chip and its driver.")
        ].concat(list(s, "overview/drives").filter(d => d.size_bytes > 0)
            .map(d => row(text(d.model), gib(d.size_bytes), "Storage device " + text(d.id)))))
    ]
}

// The meaning of these raw driver values is not confirmed on every model, so show them as-is.
function rawValue(v) {
    return "Raw value " + v + " (meaning not confirmed)"
}

function bios(s, authorized) {
    const passwordSet = at(s, "firmware/bios/password_set")
    // Values come from the authorized read when the user approved it; otherwise they are not read yet.
    // QVariantList may reach QML as an array-like object rather than a true Array, so check length.
    const raw = authorized ? authorized.settings : undefined
    const live = raw && raw.length !== undefined ? Array.from(raw) : null
    const source = live || list(s, "firmware/bios/settings")
    const settings = source.map(x => {
        const name = String(x.display_name || x.name || "").replace(/([a-z])([A-Z])/g, "$1 $2")
        let value
        if (!live)
            value = "Not read yet"
        else
            value = x.readable ? text(x.value) : "Not readable by Linux"
        const help = x.editable ? "Can be changed with the ThinkHub command line. Takes effect after a restart." : ""
        return row(name, value, help)
    })
    return [
        section("BIOS (startup software)", "The BIOS starts your laptop before Linux loads. Keeping it updated improves stability and security.", [
            row("Version", text(at(s, "hardware/system/bios_version")), ""),
            row("Release date", text(at(s, "hardware/system/bios_date")), ""),
            row("Update service", s.firmware && s.firmware.client_installed ? "Installed" : "Not installed",
                "fwupd is the service that delivers BIOS updates from Lenovo's catalog."),
            row("Restart needed", text(at(s, "firmware/bios/pending_reboot")), "A BIOS change is waiting for a restart."),
            row("BIOS password", passwordSet === true ? "Set" : passwordSet === false ? "Not set" : NA,
                "ThinkHub does not handle BIOS passwords. Options are hidden or refused while one is set.")
        ], "ThinkHub does not install BIOS updates. You will be warned first when you check and prepare them in the GTK app or with the command line."),
        section("BIOS options", "Options stored in the BIOS, such as Fn key behaviour and USB charging. Reading the current values asks for your administrator password.", settings,
                settings.length ? "" : "No BIOS options were reported.")
    ]
}

function health(s) {
    const seen = {}
    const features = list(s, "hardware/capabilities").filter(c => {
        const key = featureKey(c.id)
        if (seen[key]) return false
        seen[key] = true
        return true
    }).map(c => {
        const key = featureKey(c.id)
        const available = c.status === "detected"
        return row(featureNames[key] || c.id, available ? "Available" : "Not available",
                   featureHelp[key] || text(c.reason))
    })
    const notices = list(s, "hardware/diagnostics").map((d, i) => {
        const match = String(d).match(/^Cannot read sensor (.+)$/)
        return match
            ? row("Sensor not readable", match[1], "Usually harmless. Some sensors are missing on certain models.")
            : row("Notice " + (i + 1), String(d), "")
    })
    const saved = at(s, "preferences") || {}
    const batteryId = (list(s, "hardware/batteries")[0] || {}).id || "BAT0"
    const savedLimit = saved.battery_thresholds && saved.battery_thresholds[batteryId]
    // Read-only: these are stored in ThinkHub and never applied to the laptop.
    const savedRows = [
        row("Battery charge limit", savedLimit ? "Start " + savedLimit.start + "%, stop " + savedLimit.end + "%" : "Not set",
            "Stored in ThinkHub only. The laptop uses the limit shown under Battery."),
        row("Preferred performance mode", has(saved.power_profile) ? modeName(saved.power_profile) : "Not set",
            "Stored in ThinkHub only. The laptop uses the mode shown under Performance & Temperature.")
    ]
    const prefError = at(s, "preferences_error")
    return [
        section("Features", "What ThinkHub found on this ThinkPad.", features,
                features.length ? "" : "No features were detected."),
        section("Notices", "Things ThinkHub could not read. Most of them are harmless.", notices,
                notices.length ? "" : "Everything ThinkHub checked could be read."),
        section("Your saved settings", "Preferences you saved in ThinkHub.", prefError ? [] : savedRows,
                prefError ? "Your saved settings could not be read: " + prefError : "")
    ]
}

function sections(key, s, authorized) {
    if (!s || s.hardware === undefined)
        return []
    switch (key) {
    case "home": return home(s)
    case "battery": return batteries(s)
    case "power": return power(s)
    case "screen": return screen(s).concat(input(s))
    case "about": return about(s)
    case "bios": return bios(s, authorized)
    case "health": return health(s)
    }
    return []
}

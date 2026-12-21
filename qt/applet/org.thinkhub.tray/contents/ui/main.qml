// ThinkHub Power & Battery as a Plasma system tray applet. It follows the layout of Plasma's own
// Power & Battery applet (power profile, battery level, health), and adds charge limit and charging
// mode. Changes apply by themselves after a short pause. Each change asks for administrator approval
// through polkit, so changes run one at a time.
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import Qt.labs.settings
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasma5support as Plasma5Support
import org.kde.kirigami as Kirigami
import org.kde.plasma.workspace.components as WorkspaceComponents

PlasmoidItem {
    id: root

    readonly property string cli: "/usr/bin/thinkpad-dashboard"
    readonly property string statusCommand: cli + " status"
    readonly property string sleepScript: "/usr/share/plasma/plasmoids/org.thinkhub.tray/contents/code/sleep-block.sh"
    readonly property string sleepStatusCommand: sleepScript + " status"
    readonly property string sleepStartCommand: sleepScript + " start"
    readonly property string sleepStopCommand: sleepScript + " stop"
    // Whether the manual block is active, from the last status check.
    property bool sleepBlockOn: false
    property int sleepStatusRevision: 0
    property bool sleepWanted: false
    property bool checkSleepResult: false
    property var otherInhibitors: []
    property var appInfo: ({})
    readonly property string inhibitorsCommand: "busctl --user --json=short get-property org.kde.Solid.PowerManagement /org/kde/Solid/PowerManagement/PolicyAgent org.kde.Solid.PowerManagement.PolicyAgent RequestedInhibitions"

    property var st: ({})
    property string loadError: ""
    property string errorText: ""
    property bool statusPending: false

    // Values the user picked that the CLI has not confirmed yet. -1 means nothing is pending.
    property int pendingProfile: -1
    property int pendingStart: -1
    property int pendingEnd: -1
    property bool syncingRange: false
    property int pendingMode: -1
    property bool awaitingStatus: false

    // Commands waiting to run, one per kind. The newest value replaces an older one.
    property var queue: []
    property string running: ""

    readonly property var hardware: st.hardware || ({})
    readonly property var battery: (hardware.batteries && hardware.batteries.length > 0) ? hardware.batteries[0] : null
    readonly property var profiles: (st.power && st.power.state && st.power.state.profiles)
        ? Array.from(st.power.state.profiles).map(p => p.id) : []
    readonly property int profileIndex: Math.max(0, profiles.indexOf(st.power && st.power.state ? st.power.state.active : ""))
    readonly property int startValue: battery && battery.charge_start_percent !== undefined ? battery.charge_start_percent : 0
    readonly property int endValue: battery && battery.charge_end_percent !== undefined ? battery.charge_end_percent : 100
    readonly property var modes: battery && battery.charge_modes ? battery.charge_modes.available : []
    readonly property bool canChangeMode: modes.indexOf("auto") >= 0 && modes.indexOf("inhibit-charge") >= 0
    readonly property int modeIndex: battery && battery.charge_modes && battery.charge_modes.active === "inhibit-charge" ? 1 : 0
    readonly property int percent: hardware.battery_overview ? Math.round(hardware.battery_overview.percent) : -1

    toolTipMainText: percent >= 0 ? i18n("Battery at %1%", percent) : i18n("Power & Battery")
    toolTipSubText: [
        timeVisible ? (battery && battery.status === "Charging" ? i18n("%1 until full", timeText()) : i18n("%1 remaining", timeText())) : "",
        sleepBlockOn ? i18n("Automatic sleep and screen locking are disabled; middle-click to re-enable")
                        : i18n("Automatic sleep and screen locking are enabled; middle-click to disable"),
        i18n("System is in %1 Power mode; scroll to change", powerModeName())
    ].filter(line => line !== "").join("\n")

    // Status and command results come back through the executable data engine.
    Plasma5Support.DataSource {
        id: executable
        engine: "executable"
        connectedSources: []
        onNewData: (source, data) => root.handleResult(source, data)
    }

    Timer {
        interval: 60000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: root.refresh()
    }

    // Waits for the user to stop moving a slider before sending the change.
    Timer {
        id: applyTimer
        interval: 800
        onTriggered: root.sendChanges()
    }

    onExpandedChanged: {
        if (root.expanded)
            root.refresh()
    }

    function refresh() {
        if (!statusPending) {
            statusPending = true
            executable.connectSource(statusCommand)
        }
        executable.connectSource(sleepStatusCommand)
        executable.connectSource(inhibitorsCommand)
    }

    // Other applications that block sleep, filtered like Plasma's list.
    function parseInhibitors(stdout) {
        const data = JSON.parse(stdout).data || []
        const seen = []
        return data.filter(item => {
            const what = String(item[0]), who = String(item[1]), mode = String(item[3])
            return mode === "block" && (what.indexOf("sleep") >= 0 || what.indexOf("idle") >= 0)
                && who !== "org.kde.plasmashell" && who !== "io.github.thinkhub.ThinkHub"
        }).filter(item => {
            const key = item[1] + "|" + item[2]
            if (seen.indexOf(key) >= 0)
                return false
            seen.push(key)
            return true
        }).map(item => ({ who: String(item[1]), why: String(item[2]), allowed: (item[4] & 2) !== 0,
                          behaviors: String(item[0]).split(":") }))
    }

    // Same sentences as Plasma's battery applet for a blocking application.
    function inhibitionText(item, prettyName) {
        const why = item.why || i18n("Unknown reason.")
        const idle = item.behaviors.indexOf("idle") >= 0
        const sleep = item.behaviors.indexOf("sleep") >= 0
        if (!item.allowed) {
            if (idle && sleep) return i18n("%1 wants to block sleep and screen locking. (%2)", prettyName, why)
            if (idle) return i18n("%1 wants to block screen locking. (%2)", prettyName, why)
            return i18n("%1 wants to block sleep. (%2)", prettyName, why)
        }
        if (idle && sleep) return i18n("%1 is also blocking sleep and screen locking. (%2)", prettyName, why)
        if (idle) return i18n("%1 is also blocking screen locking. (%2)", prettyName, why)
        return i18n("%1 is also blocking sleep. (%2)", prettyName, why)
    }

    function setInhibitionAllowed(who, why, allowed) {
        executable.connectSource(sleepScript + " allow " + shq(who) + " " + shq(why) + " " + (allowed ? "true" : "false"))
    }

    function powerModeName() {
        const id = st.power && st.power.state ? st.power.state.active : ""
        return ({ "power-saver": i18n("Power Saver"), "balanced": i18n("Balanced"), "performance": i18n("Performance") })[id] || id
    }

    // Scroll on the tray icon moves one power profile at a time.
    function changeProfile(step) {
        const next = profileIndex + step
        if (!battery || next < 0 || next >= profiles.length)
            return
        pendingProfile = next
        sendChanges()
    }

    function setSleepBlock(on) {
        sleepWanted = on
        checkSleepResult = true
        executable.connectSource(on ? sleepStartCommand : sleepStopCommand)
    }

    // Quotes a value for the shell. Other apps choose these names and reasons, so they are never trusted.
    function shq(text) {
        return "'" + String(text).replace(/'/g, "'\\''") + "'"
    }

    function clearPending() {
        pendingProfile = -1
        pendingStart = -1
        pendingEnd = -1
        pendingMode = -1
    }

    function enqueue(key, command) {
        queue = queue.filter(item => item.key !== key).concat([{ key: key, command: command }])
        if (running === "")
            runNext()
    }

    function runNext() {
        if (queue.length === 0) {
            running = ""
            return
        }
        const next = queue[0]
        queue = queue.slice(1)
        running = next.key
        errorText = ""
        executable.connectSource(next.command)
    }

    // Turns the pending values into commands. Only values that differ from the laptop are sent.
    function sendChanges() {
        if (!battery)
            return
        let sent = false
        if (pendingProfile >= 0 && pendingProfile !== profileIndex && profiles[pendingProfile] !== undefined) {
            enqueue("profile", cli + " power set " + profiles[pendingProfile])
            sent = true
        }
        if (!sent && running === "")
            clearPending()
    }

    // True when the staged charge limit differs from the laptop's current values.
    readonly property bool rangeChanged: pendingStart >= 0 && !!battery
                                         && (pendingStart !== startValue || pendingEnd !== endValue)

    // Drops the staged charge limit and returns the handles to the laptop's values.
    function resetRange() {
        pendingStart = -1
        pendingEnd = -1
    }

    // Sends only the charge limit, when the user presses Apply.
    function applyRange() {
        if (!rangeChanged)
            return
        enqueue("range", cli + " apply '" + JSON.stringify({ kind: "battery_thresholds", battery: battery.id,
                                                            start: pendingStart, end: pendingEnd }) + "'")
    }

    function setMode(index) {
        if (!battery || index === modeIndex)
            return
        pendingMode = index
        const value = index === 1 ? "inhibit-charge" : "auto"
        enqueue("mode", cli + " apply '" + JSON.stringify({ kind: "battery_charge_mode", battery: battery.id, mode: value }) + "'")
    }

    function handleResult(source, data) {
        executable.disconnectSource(source)
        const exitCode = data["exit code"]
        const stdout = data["stdout"] || ""
        const stderr = (data["stderr"] || "").trim()

        if (source === sleepStatusCommand) {
            sleepBlockOn = stdout.trim() === "on"
            sleepStatusRevision += 1
            if (checkSleepResult) {
                checkSleepResult = false
                if (sleepBlockOn !== sleepWanted)
                    errorText = i18n("Could not change the sleep block.")
            }
            return
        }
        if (source === inhibitorsCommand) {
            try {
                otherInhibitors = parseInhibitors(stdout)
                for (const item of otherInhibitors)
                    if (!Object.prototype.hasOwnProperty.call(appInfo, item.who))
                        executable.connectSource(sleepScript + " app-info " + shq(item.who))
            } catch (e) {
                otherInhibitors = []
            }
            return
        }
        if (source.indexOf(sleepScript + " app-info ") === 0) {
            const prefix = sleepScript + " app-info "
            const who = source.slice(prefix.length).slice(1, -1).split("'\\''").join("'")
            const parts = stdout.replace(/\n+$/, "").split("\t")
            const info = {}
            info[who] = { name: parts[0] || who, icon: parts[1] || "applications-other-symbolic" }
            appInfo = Object.assign({}, appInfo, info)
            return
        }
        if (source.indexOf(sleepScript + " allow ") === 0) {
            executable.connectSource(inhibitorsCommand)
            return
        }
        if (source === sleepStartCommand || source === sleepStopCommand) {
            if (exitCode !== 0) {
                errorText = i18n("Could not change the sleep block.")
                checkSleepResult = false
            }
            executable.connectSource(sleepStatusCommand)
            return
        }

        if (source === statusCommand) {
            statusPending = false
            if (exitCode === 0) {
                try {
                    st = JSON.parse(stdout)
                    loadError = ""
                } catch (e) {
                    loadError = i18n("Could not read the battery status.")
                }
            } else {
                loadError = stderr !== "" ? stderr : i18n("Could not read the battery status.")
            }
            if (awaitingStatus) {
                awaitingStatus = false
                clearPending()
            }
            return
        }
        // Settings windows opened from the context menu need no follow-up.
        if (/^(kinfocenter|systemsettings|kcmshell6) /.test(source))
            return

        running = ""
        if (exitCode !== 0) {
            // A refused approval stops the queue, and the controls go back to the laptop's values.
            queue = []
            clearPending()
            errorText = stderr.indexOf("Not authorized") >= 0 || stderr.indexOf("cancelled") >= 0
                ? i18n("Administrator approval was not given, so nothing was changed.") : (stderr || i18n("The change failed."))
            refresh()
            return
        }
        if (queue.length > 0) {
            runNext()
            return
        }
        awaitingStatus = true
        refresh()
    }

    // The active power profile as the Breeze icon names use it. Unknown profiles count as balanced.
    function profileKey() {
        const id = st.power && st.power.state ? st.power.state.active : ""
        if (id === "power-saver" || id === "low-power")
            return "powersave"
        if (id === "performance")
            return "performance"
        return "balanced"
    }

    // Breeze battery icons come in level, charging, and power profile variants, like the applet's tray icon.
    function profileSuffix() {
        return "-profile-" + profileKey()
    }

    function batteryIcon(withProfile) {
        if (percent < 0)
            return "battery-missing"
        const level = Math.max(0, Math.min(100, Math.round(percent / 10) * 10))
        const charging = battery && battery.status === "Charging" ? "-charging" : ""
        return "battery-" + String(level).padStart(3, "0") + charging + (withProfile === false ? "" : profileSuffix())
    }

    // The status word the applet shows next to the battery level.
    function chargingText() {
        return battery ? statusText(battery.status) : ""
    }

    // Translates the battery status word from the backend.
    function statusText(status) {
        const names = { "Charging": i18n("Charging"), "Discharging": i18n("Discharging"),
                        "Full": i18n("Fully Charged"), "Not charging": i18n("Not Charging") }
        return names[status] || String(status || "")
    }

    // Remaining time while discharging, or time to full while charging, from energy and power.
    readonly property bool timeVisible: !!battery && (battery.status === "Discharging" || battery.status === "Charging")
    readonly property string timeLabel: battery && battery.status === "Charging" ? i18n("Time To Full:") : i18n("Remaining Time:")
    function timeText() {
        if (!battery || !(battery.power_w > 0))
            return i18n("Unknown")
        const energy = battery.status === "Charging"
            ? battery.energy_full_wh - battery.energy_now_wh : battery.energy_now_wh
        const minutes = Math.round(energy / battery.power_w * 60)
        if (!isFinite(minutes) || minutes < 0)
            return i18n("Unknown")
        return Math.floor(minutes / 60) + ":" + String(minutes % 60).padStart(2, "0")
    }

    function modeName(id) {
        return ({ "power-saver": i18n("Power saver"), "balanced": i18n("Balanced"), "performance": i18n("Performance") })[id] || id
    }

    // Stored in the user's own settings file. The applet has no settings page, so there is no KConfigXT schema.
    Settings {
        id: prefs
        category: "ThinkHubPowerBattery"
        property bool showPercentage: false
    }

    function launch(command) {
        executable.connectSource(command)
    }

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: i18n("Open ThinkHub")
            icon.name: "io.github.thinkhub.ThinkHub"
            onTriggered: root.launch("thinkhub-qt")
        },
        PlasmaCore.Action {
            text: i18n("Show Energy Information…")
            icon.name: "info-symbolic"
            onTriggered: root.launch("kinfocenter kcm_energyinfo")
        },
        PlasmaCore.Action {
            text: i18n("Show Battery Percentage on Icon When Not Fully Charged")
            icon.name: "format-number-percent-symbolic"
            checkable: true
            checked: prefs.showPercentage
            onTriggered: prefs.showPercentage = checked
        },
        PlasmaCore.Action {
            text: i18n("Configure Power Management…")
            icon.name: "configure-symbolic"
            onTriggered: root.launch("systemsettings kcm_powerdevilprofilesconfig")
        }
    ]

    // Same tray drawing as Plasma's battery applet: its BatteryIcon for the level, charging state and
    // power profile, and its BadgeOverlay for the percentage.
    function powerProfileIconName() {
        return profileKey() === "balanced" ? "" : profileKey()
    }

    compactRepresentation: MouseArea {
        id: compact
        Layout.minimumWidth: Kirigami.Units.iconSizes.small
        Layout.minimumHeight: Kirigami.Units.iconSizes.small
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
        onClicked: (mouse) => {
            if (mouse.button === Qt.MiddleButton)
                root.setSleepBlock(!root.sleepBlockOn)
            else
                root.expanded = !root.expanded
        }
        onWheel: (wheel) => root.changeProfile(wheel.angleDelta.y > 0 ? 1 : -1)

        WorkspaceComponents.BatteryIcon {
            id: batteryIcon
            anchors.fill: parent
            active: compact.containsMouse
            hasBattery: root.percent >= 0
            percent: Math.max(0, root.percent)
            pluggedIn: !!root.battery && root.battery.status === "Charging"
            isSomehowFullyCharged: !!root.battery && root.battery.status === "Full"
            preferSymbolic: true
            powerProfileIconName: root.powerProfileIconName()
        }

        WorkspaceComponents.BadgeOverlay {
            id: badge
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            visible: prefs.showPercentage && root.percent >= 0
                     && !(root.battery && root.battery.status === "Full")
            text: i18nc("battery percentage below battery icon", "%1%", root.percent)
            // Centered when the badge is wider than the icon, as in the applet.
            states: [
                State {
                    when: badge.width >= batteryIcon.width
                    AnchorChanges {
                        target: badge
                        anchors.right: undefined
                        anchors.horizontalCenter: compact.horizontalCenter
                    }
                }
            ]
        }
    }

    fullRepresentation: Item {
        implicitWidth: Kirigami.Units.gridUnit * 22
        implicitHeight: body.implicitHeight + Kirigami.Units.largeSpacing * 2

        // Puts the charge limit handles back on the laptop's values, without treating it as a user change.
        // Handles only hold real values once the slider has a width, so this waits for layout and never
        // overwrites a staged change.
        function syncRange() {
            if (root.pendingStart >= 0 || rangeSlider.width <= 0)
                return
            root.syncingRange = true
            rangeSlider.first.value = root.startValue
            rangeSlider.second.value = root.endValue
            root.syncingRange = false
        }

        Connections {
            target: root
            function onStartValueChanged() { syncRange() }
            function onEndValueChanged() { syncRange() }
            function onPendingStartChanged() { if (root.pendingStart < 0) syncRange() }
        }

        // Each section has its icon in a left column and its content in a right column, like the applet.
        ColumnLayout {
            id: body
            x: Kirigami.Units.largeSpacing
            y: Kirigami.Units.largeSpacing
            width: parent.width - Kirigami.Units.largeSpacing * 2
            spacing: Kirigami.Units.largeSpacing

            // Power profile.
            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.gridUnit
                Kirigami.Icon {
                    source: "battery-profile-balanced-symbolic"
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 0
                    RowLayout {
                        Layout.fillWidth: true
                        QQC2.Label {
                            Layout.fillWidth: true
                            text: i18n("Power Profile")
                        }
                        QQC2.Label {
                            text: root.modeName(root.profiles[profileSlider.value] || "")
                        }
                    }
                    QQC2.Slider {
                        id: profileSlider
                        Layout.fillWidth: true
                        from: 0
                        to: Math.max(0, root.profiles.length - 1)
                        stepSize: 1
                        snapMode: QQC2.Slider.SnapAlways
                        enabled: root.profiles.length > 1
                        Binding {
                            target: profileSlider
                            property: "value"
                            value: root.profileIndex
                            when: root.pendingProfile < 0
                        }
                        onValueChanged: {
                            if (value !== root.profileIndex || root.pendingProfile >= 0) {
                                root.pendingProfile = Math.round(value)
                                applyTimer.restart()
                            }
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        Kirigami.Icon {
                            source: "battery-profile-powersave-symbolic"
                            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                        }
                        Item { Layout.fillWidth: true }
                        Kirigami.Icon {
                            source: "battery-profile-performance-symbolic"
                            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                        }
                    }
                }
            }

            // Battery level and health.
            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.gridUnit
                Kirigami.Icon {
                    source: root.batteryIcon(false)
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing
                    RowLayout {
                        Layout.fillWidth: true
                        QQC2.Label {
                            Layout.fillWidth: true
                            text: i18n("Battery")
                        }
                        QQC2.Label {
                            text: root.percent >= 0 ? root.chargingText() + "  " + root.percent + "%" : i18n("No battery")
                        }
                    }
                    QQC2.ProgressBar {
                        Layout.fillWidth: true
                        from: 0
                        to: 100
                        value: Math.max(0, root.percent)
                    }
                    // Time and health share one line to keep the section short.
                    RowLayout {
                        Layout.fillWidth: true
                        visible: !!root.battery
                        QQC2.Label {
                            visible: root.timeVisible
                            font: Kirigami.Theme.smallFont
                            text: root.timeLabel + " " + root.timeText()
                        }
                        Item { Layout.fillWidth: true }
                        QQC2.Label {
                            font: Kirigami.Theme.smallFont
                            text: i18n("Battery Health:") + " " + (root.battery && root.battery.health_percent !== undefined
                                  ? Math.round(root.battery.health_percent) + "%" : i18n("Unknown"))
                        }
                    }
                }
            }

            // Charge limit: start and stop handles in 5% steps, with marks every 10%.
            RowLayout {
                Layout.fillWidth: true
                visible: !!root.battery
                spacing: Kirigami.Units.gridUnit
                Kirigami.Icon {
                    source: "battery-050"
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing
                    // The start and stop summary sits on the title line.
                    RowLayout {
                        Layout.fillWidth: true
                        QQC2.Label {
                            Layout.fillWidth: true
                            text: i18n("Charge limit")
                        }
                        QQC2.Label {
                            font: Kirigami.Theme.smallFont
                            opacity: 0.8
                            text: i18n("Start below %1%, stop at %2%", rangeSlider.first.value, rangeSlider.second.value)
                        }
                    }
                    QQC2.RangeSlider {
                        id: rangeSlider
                        Layout.fillWidth: true
                        from: 0
                        to: 100
                        stepSize: 5
                        snapMode: QQC2.RangeSlider.SnapAlways
                        onWidthChanged: syncRange()
                        Component.onCompleted: syncRange()
                        // Only a handle the user is holding or has focus on stages a change; Apply sends it.
                        // Programmatic moves from the laptop's values are ignored.
                        first.onValueChanged: {
                            if (!root.syncingRange && (first.pressed || second.pressed || first.activeFocus || second.activeFocus)) {
                                root.pendingStart = first.value
                                root.pendingEnd = second.value
                            }
                        }
                        second.onValueChanged: {
                            if (!root.syncingRange && (first.pressed || second.pressed || first.activeFocus || second.activeFocus)) {
                                root.pendingStart = first.value
                                root.pendingEnd = second.value
                            }
                        }
                    }
                    Item {
                        Layout.fillWidth: true
                        implicitHeight: Kirigami.Units.gridUnit
                        Repeater {
                            model: 11
                            QQC2.Label {
                                required property int index
                                x: rangeSlider.leftPadding + (rangeSlider.availableWidth * index / 10) - width / 2
                                font: Kirigami.Theme.smallFont
                                opacity: 0.65
                                text: index * 10
                            }
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        Item { Layout.fillWidth: true }
                        QQC2.Button {
                            text: i18n("Reset")
                            icon.name: "edit-undo-symbolic"
                            enabled: root.rangeChanged
                            onClicked: root.resetRange()
                        }
                        QQC2.Button {
                            text: i18n("Apply")
                            icon.name: "dialog-ok-apply-symbolic"
                            enabled: root.rangeChanged && root.running === ""
                            onClicked: root.applyRange()
                        }
                    }
                }
            }

            // Charging mode.
            RowLayout {
                Layout.fillWidth: true
                visible: !!root.battery && root.canChangeMode
                spacing: Kirigami.Units.gridUnit
                Kirigami.Icon {
                    source: "battery-050-charging"
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    text: i18n("Charging mode")
                }
                QQC2.ComboBox {
                    id: modeBox
                    model: [i18n("Normal"), i18n("Paused while plugged in")]
                    Binding {
                        target: modeBox
                        property: "currentIndex"
                        value: root.modeIndex
                        when: root.pendingMode < 0
                    }
                    onActivated: (index) => root.setMode(index)
                }
            }

            // Manual sleep and screen lock block, with the warning and the other blockers, like the applet.
            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.gridUnit
                Kirigami.Icon {
                    source: root.sleepBlockOn ? "system-suspend-inhibited" : "system-suspend-uninhibited"
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing
                    RowLayout {
                        Layout.fillWidth: true
                        QQC2.Switch {
                            id: sleepSwitch
                            checked: root.sleepBlockOn
                            // Follows every status reply, so a failed start or stop shows the real state.
                            Connections {
                                target: root
                                function onSleepStatusRevisionChanged() { sleepSwitch.checked = root.sleepBlockOn }
                            }
                            onClicked: root.setSleepBlock(checked)
                        }
                        QQC2.Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: i18n("Manually Block Sleep and Screen Locking")
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        visible: root.sleepBlockOn
                        Kirigami.Icon {
                            source: "state-warning-symbolic"
                            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                        }
                        QQC2.Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            font: Kirigami.Theme.smallFont
                            text: i18n("This will result in higher energy consumption.")
                        }
                    }
                    Repeater {
                        model: root.otherInhibitors
                        delegate: RowLayout {
                            id: blocker
                            required property var modelData
                            Layout.fillWidth: true
                            Kirigami.Icon {
                                source: (root.appInfo[blocker.modelData.who] || {}).icon || "applications-other-symbolic"
                                Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                                Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                            }
                            QQC2.Label {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                font: Kirigami.Theme.smallFont
                                text: root.inhibitionText(blocker.modelData,
                                      (root.appInfo[blocker.modelData.who] || {}).name || blocker.modelData.who)
                            }
                            QQC2.Button {
                                text: blocker.modelData.allowed ? i18n("Unblock") : i18n("Allow")
                                icon.name: blocker.modelData.allowed ? "window-close-symbolic" : "dialog-ok-symbolic"
                                onClicked: root.setInhibitionAllowed(blocker.modelData.who, blocker.modelData.why, !blocker.modelData.allowed)
                            }
                        }
                    }
                }
            }

            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                visible: root.errorText !== ""
                color: Kirigami.Theme.negativeTextColor
                text: root.errorText
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                visible: root.loadError !== ""
                color: Kirigami.Theme.negativeTextColor
                text: root.loadError
            }
        }
    }
}

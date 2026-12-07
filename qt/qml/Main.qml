// Window layout follows KDE System Settings: searchable, grouped sidebar, page header, content.
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "pages.js" as Pages

QQC2.ApplicationWindow {
    id: window

    required property var backend

    readonly property var pages: [
        { key: "home", title: "Home", blurb: "Your ThinkPad at a glance", icon: "go-home", group: "" },
        { key: "battery", title: "Battery", blurb: "Charge level, health and charging limits", icon: "battery", group: "Battery & Power" },
        { key: "power", title: "Performance & Temperature", blurb: "Performance mode, fan and temperatures", icon: "preferences-system-power-management", group: "Battery & Power" },
        { key: "screen", title: "Screen & Input", blurb: "Screens, keyboard, mouse and touchpad", icon: "preferences-desktop-display", group: "Screen & Input" },
        { key: "about", title: "About This ThinkPad", blurb: "Model, software and hardware", icon: "hwinfo", group: "This ThinkPad" },
        { key: "bios", title: "BIOS & Updates", blurb: "Startup software and its options", icon: "cpu", group: "This ThinkPad" },
        { key: "health", title: "Health Check", blurb: "Detected features and anything that could not be read", icon: "utilities-system-monitor", group: "This ThinkPad" }
    ]
    readonly property int pageCount: pages.length
    property int currentIndex: 0
    readonly property var page: pages[currentIndex]
    // BIOS values read with administrator approval; null until the user asks for them.
    property var biosValues: null
    readonly property var sections: Pages.sections(page.key, backend.status, biosValues)
    readonly property var banner: Pages.summary(backend.status)
    readonly property var shown: pages.map((p, i) => Object.assign({ index: i }, p))
        .filter(p => (p.title + " " + p.group).toLowerCase().includes(search.text.toLowerCase()))

    // Unapplied battery edits: { range: {battery, title, from, start, end} | null, mode: {battery, from, value, label} | null }.
    property var pendingBattery: ({})
    readonly property bool batteryDirty: !!pendingBattery.range || !!pendingBattery.mode
    // Battery commands still to run, the confirmed list, and what to do once they all succeed.
    property var batteryQueue: []
    property var batteryCommands: []
    property var afterBatteryApply: null
    // What to do after the user decides about unapplied battery edits (apply, discard, or stay).
    property var afterLeave: null

    // A dropdown choice for another page waiting for the user's confirmation.
    property var pendingChange: null
    property string actionStatus: ""
    property bool actionIsError: false

    // Bumped to move sliders and dropdowns back to the current values.
    property int sliderReset: 0

    function setStatus(text, isError) {
        actionStatus = text
        actionIsError = isError
    }

    // Plain wording for the errors people hit most.
    function friendly(error) {
        if (error.indexOf("Not authorized") >= 0 || error.indexOf("cancelled") >= 0)
            return "Administrator approval was not given, so nothing was changed."
        return error
    }

    function stageRange(change, start, end) {
        const same = start === change.start && end === change.end
        pendingBattery = Object.assign({}, pendingBattery, {
            range: same ? null : { battery: change.battery, title: change.title, from: { start: change.start, end: change.end }, start: start, end: end }
        })
    }

    // Keeps the stop at least 5% above the start, then stages the result.
    function stageFromSlider(change, limits) {
        let start = limits.first.value
        let end = limits.second.value
        if (end < start + 5) {
            end = Math.min(100, start + 5)
            start = Math.min(start, end - 5)
            limits.first.value = start
            limits.second.value = end
        }
        stageRange(change, start, end)
    }

    function stageMode(change, index) {
        const same = index === change.index
        pendingBattery = Object.assign({}, pendingBattery, {
            mode: same ? null : { battery: change.battery, value: change.values[index], label: change.labels[index], from: change.labels[change.index] }
        })
    }

    // The CLI commands for the staged battery edits, with a summary for the confirmation.
    function batteryPlan() {
        const list = []
        const r = pendingBattery.range
        if (r)
            list.push({ args: ["apply", JSON.stringify({ kind: "battery_thresholds", battery: r.battery, start: r.start, end: r.end })],
                        summary: "Charge limit: start below " + r.from.start + "%, stop at " + r.from.end + "% → start below " + r.start + "%, stop at " + r.end + "%" })
        const m = pendingBattery.mode
        if (m)
            list.push({ args: ["apply", JSON.stringify({ kind: "battery_charge_mode", battery: m.battery, mode: m.value })],
                        summary: "Charging mode: " + m.from + " → " + m.label })
        return list
    }

    // Asks for confirmation, then runs the battery commands one by one. `next` runs after success.
    function startBatteryApply(next) {
        const list = batteryPlan()
        if (list.length === 0) {
            if (next) next()
            return
        }
        batteryCommands = list
        afterBatteryApply = next
        confirmBattery.open()
    }

    function runBatteryQueue() {
        if (batteryQueue.length === 0) {
            pendingBattery = ({})
            setStatus("Done. The battery page shows the new values.", false)
            sliderReset++
            backend.refresh()
            const next = afterBatteryApply
            afterBatteryApply = null
            if (next) next()
            return
        }
        const command = batteryQueue[0]
        batteryQueue = batteryQueue.slice(1)
        setStatus("Working…", false)
        backend.runCommand(command.args, "battery")
    }

    // Navigation asks first when battery edits are not applied yet.
    function leaveWith(action) {
        if (!batteryDirty) {
            action()
            return
        }
        afterLeave = action
        leaveBattery.open()
    }

    function goTo(index) {
        if (index === currentIndex)
            return
        leaveWith(() => { currentIndex = index })
    }

    function requestChange(change, index) {
        if (index === change.index) {
            return
        }
        pendingChange = Pages.changeFor(change, index)
        confirmChange.open()
    }

    function open(key) {
        goTo(pages.findIndex(p => p.key === key))
    }

    width: Kirigami.Units.gridUnit * 56
    height: Kirigami.Units.gridUnit * 46
    minimumWidth: Kirigami.Units.gridUnit * 40
    minimumHeight: Kirigami.Units.gridUnit * 25
    visible: true
    title: page.title

    onCurrentIndexChanged: scroll.contentItem.contentY = 0
    onClosing: close => {
        if (batteryDirty) {
            close.accepted = false
            afterLeave = () => window.close()
            leaveBattery.open()
        }
    }
    // Waking the laptop or returning to the window refreshes at once instead of waiting for the timer.
    onActiveChanged: if (active) window.backend.refresh()

    Shortcut { sequences: [StandardKey.Find]; onActivated: search.forceActiveFocus() }
    Shortcut { sequences: [StandardKey.Quit]; onActivated: Qt.quit() }
    Shortcut { sequences: [StandardKey.Close]; onActivated: window.close() }
    Shortcut { sequences: ["F5"]; onActivated: window.backend.refresh() }
    Repeater {
        model: window.pageCount
        Item {
            required property int index
            Shortcut { sequences: ["Alt+" + (index + 1)]; onActivated: window.goTo(index) }
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Sidebar
        ColumnLayout {
            Layout.fillWidth: false
            Layout.preferredWidth: Kirigami.Units.gridUnit * 16
            Layout.fillHeight: true
            spacing: 0

            QQC2.ToolBar {
                id: sidebarBar
                Layout.fillWidth: true
                Layout.preferredHeight: Kirigami.Units.gridUnit * 3

                RowLayout {
                    anchors.fill: parent
                    Kirigami.SearchField {
                        id: search
                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.smallSpacing
                        placeholderText: "Find a page"
                    }
                    QQC2.ToolButton {
                        icon.name: "application-menu"
                        Accessible.name: "Menu"
                        onClicked: menu.popup(this, 0, height)

                        QQC2.Menu {
                            id: menu
                            QQC2.MenuItem {
                                text: "Refresh now"
                                icon.name: "view-refresh"
                                onTriggered: window.backend.refresh()
                            }
                            QQC2.MenuItem {
                                text: "About ThinkHub"
                                icon.name: "help-about"
                                onTriggered: about.open()
                            }
                            QQC2.MenuItem {
                                text: "Quit"
                                icon.name: "application-exit"
                                onTriggered: Qt.quit()
                            }
                        }
                    }
                }
            }

            QQC2.ScrollView {
                id: sidebarScroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff
                Kirigami.Theme.colorSet: Kirigami.Theme.View
                Kirigami.Theme.inherit: false
                background: Rectangle { color: Kirigami.Theme.backgroundColor }

                ColumnLayout {
                    width: sidebarScroll.availableWidth
                    spacing: 0

                    Repeater {
                        model: window.shown

                        delegate: ColumnLayout {
                            id: entry

                            required property var modelData
                            required property int index

                            Layout.fillWidth: true
                            spacing: 0

                            Kirigami.ListSectionHeader {
                                Layout.fillWidth: true
                                visible: entry.modelData.group !== ""
                                    && (entry.index === 0 || window.shown[entry.index - 1].group !== entry.modelData.group)
                                text: entry.modelData.group
                            }

                            QQC2.ItemDelegate {
                                Layout.fillWidth: true
                                text: entry.modelData.title
                                icon.name: entry.modelData.icon
                                icon.width: Kirigami.Units.iconSizes.smallMedium
                                icon.height: Kirigami.Units.iconSizes.smallMedium
                                readonly property bool current: window.currentIndex === entry.modelData.index
                                background: Rectangle {
                                    anchors.fill: parent
                                    anchors.margins: Kirigami.Units.smallSpacing / 2
                                    anchors.leftMargin: Kirigami.Units.smallSpacing
                                    anchors.rightMargin: Kirigami.Units.smallSpacing
                                    radius: Kirigami.Units.cornerRadius
                                    color: Qt.alpha(Kirigami.Theme.highlightColor,
                                                    parent.current ? 0.3 : parent.hovered ? 0.12 : 0)
                                }
                                onClicked: window.goTo(entry.modelData.index)
                            }
                        }
                    }
                }
            }
        }

        Kirigami.Separator { Layout.fillHeight: true }

        // Page
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            QQC2.ToolBar {
                Layout.fillWidth: true
                Layout.preferredHeight: sidebarBar.Layout.preferredHeight

                ColumnLayout {
                    anchors.verticalCenter: parent.verticalCenter
                    x: Kirigami.Units.largeSpacing * 2
                    spacing: 0

                    Kirigami.Heading {
                        text: window.page.title
                    }
                    QQC2.Label {
                        text: window.page.blurb
                        font: Kirigami.Theme.smallFont
                        opacity: 0.7
                    }
                }
            }

            Kirigami.InlineMessage {
                Layout.fillWidth: true
                position: Kirigami.InlineMessage.Position.Header
                type: Kirigami.MessageType.Error
                visible: window.backend.error !== ""
                text: (window.backend.status.hardware === undefined ? "No hardware data yet: " : "Showing older data. ")
                    + window.backend.error
            }

            QQC2.Label {
                Layout.fillWidth: true
                Layout.leftMargin: Kirigami.Units.largeSpacing
                Layout.topMargin: Kirigami.Units.smallSpacing
                wrapMode: Text.Wrap
                visible: window.actionStatus !== ""
                color: window.actionIsError ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
                text: window.actionStatus
            }

            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: window.page.key === "home" && window.banner !== null
                type: window.banner === null ? Kirigami.MessageType.Information
                    : window.banner.type === "error" ? Kirigami.MessageType.Error
                    : window.banner.type === "warning" ? Kirigami.MessageType.Warning
                    : Kirigami.MessageType.Positive
                text: window.banner === null ? "" : window.banner.text
            }

            QQC2.ScrollView {
                id: scroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff

                Item {
                    width: scroll.availableWidth
                    implicitHeight: body.implicitHeight + Kirigami.Units.gridUnit * 2

                    ColumnLayout {
                        id: body

                        y: Kirigami.Units.gridUnit
                        anchors.horizontalCenter: parent.horizontalCenter
                        width: Math.min(parent.width - Kirigami.Units.gridUnit * 2, Kirigami.Units.gridUnit * 38)
                        spacing: Kirigami.Units.largeSpacing

                        ColumnLayout {
                            visible: window.page.key === "bios"
                            Layout.fillWidth: true
                            spacing: Kirigami.Units.smallSpacing

                            Kirigami.Separator { Layout.fillWidth: true }
                            QQC2.Label {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                opacity: 0.8
                                text: "Current BIOS values can be read only with administrator access. Your system will ask for approval."
                            }
                            QQC2.Button {
                                text: "Read current values…"
                                icon.name: "view-refresh"
                                onClicked: {
                                    biosStatus.text = "Waiting for administrator approval…"
                                    window.backend.readBios()
                                }
                            }
                            QQC2.Label {
                                id: biosStatus
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                visible: text !== ""
                            }
                        }

                        // Each group of settings on the page.
                        Repeater {
                            model: window.sections.length

                            delegate: ColumnLayout {
                                id: block

                                required property int index
                                readonly property var data_: window.sections[index] ?? { title: "", description: "", rows: [], note: "" }

                                Layout.fillWidth: true
                                spacing: Kirigami.Units.smallSpacing

                                Kirigami.Separator {
                                    visible: block.index > 0
                                    Layout.fillWidth: true
                                    Layout.bottomMargin: Kirigami.Units.largeSpacing
                                }
                                QQC2.Label {
                                    visible: block.data_.title !== ""
                                    text: block.data_.title
                                    font.bold: true
                                }
                                QQC2.Label {
                                    visible: block.data_.description !== ""
                                    Layout.fillWidth: true
                                    wrapMode: Text.Wrap
                                    opacity: 0.8
                                    text: block.data_.description
                                }

                                Repeater {
                                    model: block.data_.rows.length

                                    delegate: GridLayout {
                                        id: line
                                        columns: 2
                                        columnSpacing: Kirigami.Units.largeSpacing

                                        required property int index
                                        readonly property var pair: block.data_.rows[index] ?? ["", "", ""]

                                        Layout.fillWidth: true
                                        Layout.leftMargin: Kirigami.Units.gridUnit

                                        ColumnLayout {
                                            Layout.preferredWidth: Kirigami.Units.gridUnit * 14
                                            Layout.minimumWidth: Kirigami.Units.gridUnit * 14
                                            Layout.maximumWidth: Kirigami.Units.gridUnit * 14
                                            Layout.alignment: Qt.AlignTop
                                            spacing: 0

                                            QQC2.Label {
                                                Layout.fillWidth: true
                                                wrapMode: Text.Wrap
                                                text: line.pair[0]
                                            }
                                            QQC2.Label {
                                                visible: text !== ""
                                                Layout.fillWidth: true
                                                wrapMode: Text.Wrap
                                                font: Kirigami.Theme.smallFont
                                                opacity: 0.65
                                                text: line.pair[2]
                                            }
                                        }
                                        // Value cell: plain text, a dropdown, or a stop-charge slider.
                                        Item {
                                            Layout.fillWidth: true
                                            Layout.alignment: Qt.AlignTop
                                            implicitHeight: rangeEditor.visible ? rangeEditor.implicitHeight
                                                : picker.visible ? picker.implicitHeight : valueText.implicitHeight

                                            // One slider with two handles: where charging starts again, and where it stops.
                                            Column {
                                                id: rangeEditor
                                                readonly property var change: line.pair[3]
                                                // Numbers, not the descriptor: a refresh must not move the handles mid-drag.
                                                readonly property int startValue: change ? change.start : 0
                                                readonly property int endValue: change ? change.end : 100
                                                visible: !!change && change.kind === "charge_range"
                                                width: parent.width
                                                spacing: Kirigami.Units.smallSpacing

                                                QQC2.Label {
                                                    text: "Start charging below " + limits.first.value + "%, stop at " + limits.second.value + "%"
                                                }
                                                QQC2.RangeSlider {
                                                    id: limits
                                                    width: parent.width
                                                    from: 0
                                                    to: 100
                                                    stepSize: 5
                                                    snapMode: QQC2.RangeSlider.SnapAlways
                                                    Binding {
                                                        target: limits.first
                                                        property: "value"
                                                        value: (window.sliderReset, rangeEditor.startValue)
                                                    }
                                                    Binding {
                                                        target: limits.second
                                                        property: "value"
                                                        value: (window.sliderReset, rangeEditor.endValue)
                                                    }
                                                    // Stage when a handle is let go (or a key is released), never while dragging.
                                                    first.onPressedChanged: if (!first.pressed) window.stageFromSlider(rangeEditor.change, limits)
                                                    second.onPressedChanged: if (!second.pressed) window.stageFromSlider(rangeEditor.change, limits)
                                                    Keys.onReleased: window.stageFromSlider(rangeEditor.change, limits)
                                                }
                                                // Markers every 10% under the bar.
                                                Item {
                                                    width: parent.width
                                                    height: Kirigami.Units.gridUnit
                                                    Repeater {
                                                        model: 11
                                                        QQC2.Label {
                                                            required property int index
                                                            x: limits.leftPadding + (limits.availableWidth * index / 10) - width / 2
                                                            font: Kirigami.Theme.smallFont
                                                            opacity: 0.65
                                                            text: index * 10
                                                        }
                                                    }
                                                }
                                            }

                                            QQC2.Label {
                                                id: valueText
                                                visible: !line.pair[3]
                                                width: parent.width
                                                horizontalAlignment: Text.AlignLeft
                                                wrapMode: Text.Wrap
                                                text: line.pair[1]
                                            }
                                            QQC2.ComboBox {
                                                id: picker
                                                visible: !!line.pair[3] && line.pair[3].kind !== "charge_range"
                                                width: Math.min(parent.width, Kirigami.Units.gridUnit * 18)
                                                model: line.pair[3] ? line.pair[3].labels : []
                                                currentIndex: (window.sliderReset, line.pair[3] ? line.pair[3].index : -1)
                                                onActivated: index => line.pair[3].kind === "charge_mode"
                                                    ? window.stageMode(line.pair[3], index)
                                                    : window.requestChange(line.pair[3], index)
                                            }
                                        }
                                    }
                                }

                                QQC2.Label {
                                    visible: text !== ""
                                    Layout.fillWidth: true
                                    Layout.leftMargin: Kirigami.Units.gridUnit
                                    wrapMode: Text.Wrap
                                    font: Kirigami.Theme.smallFont
                                    opacity: 0.8
                                    text: block.data_.note
                                }
                            }
                        }

                        ColumnLayout {
                            visible: window.page.key === "health"
                            Layout.fillWidth: true
                            spacing: Kirigami.Units.smallSpacing

                            Kirigami.Separator { Layout.fillWidth: true }
                            QQC2.Label {
                                text: "Share with support"
                                font.bold: true
                            }
                            QQC2.Label {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                opacity: 0.8
                                text: "Save a report to review before sending. It includes your model, software versions and sensor readings. Names of programs that hold power modes are removed."
                            }
                            QQC2.Button {
                                text: "Save report…"
                                icon.name: "document-save"
                                onClicked: reportDialog.open()
                            }
                            QQC2.Label {
                                id: reportStatus
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                visible: text !== ""
                            }
                        }

                        ColumnLayout {
                            visible: window.page.key === "home"
                            Layout.fillWidth: true
                            spacing: Kirigami.Units.largeSpacing

                            Kirigami.Separator { Layout.fillWidth: true }
                            QQC2.Label {
                                text: "Go to"
                                font.bold: true
                            }
                            GridLayout {
                                Layout.fillWidth: true
                                columns: 2

                                Repeater {
                                    model: ["battery", "power", "screen", "about"]

                                    delegate: PageButton {
                                        required property string modelData
                                        readonly property var target: window.pages.find(p => p.key === modelData)
                                        label: target.title
                                        iconName: target.icon
                                        onClicked: window.open(modelData)
                                    }
                                }
                            }
                        }
                    }
                }
            }

        QQC2.ToolBar {
            Layout.fillWidth: true
            visible: window.page.key === "battery"
            position: QQC2.ToolBar.Footer

            RowLayout {
                anchors.fill: parent
                QQC2.Label {
                    Layout.leftMargin: Kirigami.Units.largeSpacing
                    visible: window.batteryDirty
                    text: "Changes not applied yet"
                    opacity: 0.8
                }
                Item { Layout.fillWidth: true }
                QQC2.Button {
                    Layout.rightMargin: Kirigami.Units.largeSpacing
                    text: "Apply"
                    icon.name: "dialog-ok-apply"
                    enabled: window.batteryDirty
                    onClicked: window.startBatteryApply(null)
                }
            }
        }
        }
    }

    FileDialog {
        id: reportDialog
        title: "Save diagnostic report"
        fileMode: FileDialog.SaveFile
        nameFilters: ["JSON files (*.json)"]
        onAccepted: {
            reportStatus.text = "Creating the report…"
            window.backend.saveReport(selectedFile.toString())
        }
    }

    Connections {
        target: window.backend
        function onCommandFinished(tag, error) {
            if (tag === "battery") {
                if (error !== "") {
                    // Keep the staged edits so the user can fix the cause and try again.
                    batteryQueue = []
                    afterBatteryApply = null
                    setStatus(friendly(error), true)
                    return
                }
                runBatteryQueue()
                return
            }
            setStatus(error === "" ? "Done. The page shows the new value." : friendly(error), error !== "")
            sliderReset++
            backend.refresh()
        }
    }

    // Confirms a change to a setting on another page. Hardware changes ask for administrator approval after this.
    Kirigami.PromptDialog {
        id: confirmChange
        title: "Confirm change"
        subtitle: window.pendingChange ? window.pendingChange.summary : ""
        standardButtons: Kirigami.Dialog.Ok | Kirigami.Dialog.Cancel

        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            opacity: 0.8
            text: !window.pendingChange ? ""
                : window.pendingChange.hardware
                    ? "This changes a setting on your laptop. Your system will ask for administrator approval."
                    : "This is saved in ThinkHub only. The laptop is not changed."
        }

        onAccepted: {
            window.setStatus("Working…", false)
            window.backend.runCommand(window.pendingChange.args, "change")
        }
        onRejected: {
            window.pendingChange = null
            // Put sliders and dropdowns back to the current values.
            window.sliderReset++
            window.backend.refresh()
        }
    }

    // Confirms the staged battery edits before anything is sent to the laptop.
    Kirigami.PromptDialog {
        id: confirmBattery
        title: "Apply battery settings?"
        subtitle: "Your system will ask for administrator approval for each change."
        standardButtons: Kirigami.Dialog.Ok | Kirigami.Dialog.Cancel

        Repeater {
            model: window.batteryCommands
            delegate: QQC2.Label {
                required property var modelData
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.bold: true
                text: modelData.summary
            }
        }

        onAccepted: {
            window.batteryQueue = window.batteryCommands.map(c => ({ args: c.args }))
            window.runBatteryQueue()
        }
        onRejected: window.afterBatteryApply = null
    }

    // Shown when the user leaves the battery page, or closes the window, with edits not applied.
    // Same wording and layout as the KDE System Settings "Apply Settings" window.
    Kirigami.PromptDialog {
        id: leaveBattery
        title: "Apply Settings"
        subtitle: "The current page has unsaved changes. Apply the changes or discard them?"
        dialogType: Kirigami.PromptDialog.Warning
        standardButtons: Kirigami.Dialog.NoButton
        customFooterActions: [
            Kirigami.Action {
                text: "Apply"
                icon.name: "dialog-ok-apply"
                onTriggered: {
                    leaveBattery.close()
                    const action = window.afterLeave
                    window.afterLeave = null
                    window.startBatteryApply(action)
                }
            },
            Kirigami.Action {
                text: "Discard"
                icon.name: "edit-delete"
                onTriggered: {
                    leaveBattery.close()
                    window.pendingBattery = ({})
                    window.sliderReset++
                    const action = window.afterLeave
                    window.afterLeave = null
                    if (action) action()
                }
            },
            Kirigami.Action {
                text: "Cancel"
                icon.name: "dialog-cancel"
                onTriggered: {
                    leaveBattery.close()
                    window.afterLeave = null
                }
            }
        ]
        onRejected: window.afterLeave = null
    }

    Connections {
        target: window.backend
        function onBiosRead(bios, error) {
            biosStatus.text = error === "" ? "Values read. They show until you close the app." : error
            if (error === "")
                window.biosValues = bios
        }
    }

    Connections {
        target: window.backend
        function onReportSaved(error) {
            reportStatus.text = error === "" ? "Report saved. Review it before you share it." : error
        }
    }

    Kirigami.PromptDialog {
        id: about
        title: "About ThinkHub"
        subtitle: "ThinkHub " + Qt.application.version + " (Qt 6). Shows what your ThinkPad is doing and what it can do. It does not change any settings."
        standardButtons: Kirigami.Dialog.Close
    }
}

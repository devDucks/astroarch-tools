import QtQuick
import QtQuick.Controls

// Text field of the light card, drawn here like CardButton.
// The Breeze Qt Quick style (org.kde.breeze, the one Plasma picks for this QGuiApplication)
// gives text fields no right-click menu: this one brings Cut, Copy, Paste and Select All
// back, so a token or a path copied on another computer (RDP, VNC) can be pasted with the
// mouse too.
TextField {
    id: field
    color: "#232629"
    placeholderTextColor: "#7a828a"
    background: Rectangle {
        radius: 4
        color: "#ffffff"
        border.width: field.activeFocus ? 2 : 1
        border.color: field.activeFocus ? "#3daee9" : "#9aa4ad"
    }

    // A password is never cut or copied out of its field
    readonly property bool secretText: echoMode !== TextInput.Normal

    // No id on the menu: ContextMenu then creates it only on the first right click
    ContextMenu.menu: Menu {
        // The selection stays while the menu has the focus
        onAboutToShow: field.persistentSelection = true
        onClosed: field.persistentSelection = false
        MenuItem {
            text: qsTr("Cut")
            icon.name: "edit-cut"
            enabled: !field.secretText && !field.readOnly && field.selectedText !== ""
            onTriggered: { field.cut(); field.forceActiveFocus() }
        }
        MenuItem {
            text: qsTr("Copy")
            icon.name: "edit-copy"
            enabled: !field.secretText && field.selectedText !== ""
            onTriggered: { field.copy(); field.forceActiveFocus() }
        }
        MenuItem {
            text: qsTr("Paste")
            icon.name: "edit-paste"
            enabled: !field.readOnly && field.canPaste
            onTriggered: { field.paste(); field.forceActiveFocus() }
        }
        MenuSeparator {}
        MenuItem {
            text: qsTr("Select All")
            icon.name: "edit-select-all"
            enabled: field.text !== ""
            onTriggered: { field.selectAll(); field.forceActiveFocus() }
        }
    }
}

import XCTest

/// Walks through the app with made-up data and, if `DEMO_PORT` names one, a real SSH server on this
/// computer. The pictures end up in the test results.
@MainActor
final class UITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-demo"]
        for k in ["DEMO_PORT", "DEMO_USER", "DEMO_KEY"] { if let v = ProcessInfo.processInfo.environment[k] { app.launchEnvironment[k] = v } }
        #if os(iOS)
        XCUIDevice.shared.orientation = isPhone ? .portrait : .landscapeLeft
        #endif
        app.launch()
    }
    private func picture(_ name: String) {
        #if os(macOS)
        let shot = app.windows.firstMatch.screenshot()
        #else
        let shot = XCUIScreen.main.screenshot()
        #endif
        let a = XCTAttachment(screenshot: shot)
        (a.name, a.lifetime) = (name, .keepAlways)
        add(a)
    }
    private func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }
    private func press(_ id: String, line: UInt = #line) {
        let e = element(id)
        XCTAssertTrue(e.waitForExistence(timeout: 15), "\(id) is not there", line: line)
        #if os(macOS)
        e.click()
        #else
        // By position: the parts of a row share its name, and pictures in it cannot be tapped.
        e.coordinate(withNormalizedOffset: .init(dx: 0.5, dy: 0.5)).tap()
        #endif
    }
    private func button(_ title: String, line: UInt = #line) {
        let e = app.buttons[title].firstMatch
        XCTAssertTrue(e.waitForExistence(timeout: 15), "\(title) is not there", line: line)
        #if os(macOS)
        e.click()
        #else
        e.tap()
        #endif
    }
    private var isPhone: Bool {
        #if os(iOS)
        UIDevice.current.userInterfaceIdiom == .phone
        #else
        false
        #endif
    }
    /// On an iPhone the places used most are tabs, the others are listed under More.
    private func go(_ id: String, _ title: String, line: UInt = #line) {
        guard isPhone else { return press(id, line: line) }
        let tab = app.tabBars.buttons[title].firstMatch
        if tab.waitForExistence(timeout: 2) { return tab.tap() }
        let more = app.tabBars.buttons["More"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 15), "no tab bar", line: line)
        more.tap()
        // The second tap leaves the page that is still open there.
        if !element(id).waitForExistence(timeout: 2) { more.tap() }
        press(id, line: line)
    }
    private func waitForScreen(_ text: String, seconds: Double = 25, line: UInt = #line) {
        let found = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == 'screen' AND (label CONTAINS %@ OR value CONTAINS %@)", text, text)).firstMatch
        XCTAssertTrue(found.waitForExistence(timeout: seconds), "the terminal never showed \(text)", line: line)
    }

    func testEverySectionOpens() {
        XCTAssertTrue(element("host-build").waitForExistence(timeout: 30))
        picture("Hosts")
        press("group-Production")
        XCTAssertTrue(element("host-web-1").waitForExistence(timeout: 10))
        picture("Group")
        for (s, title) in [("dashboard", "Dashboard"), ("monitor", "Monitor"), ("files", "SFTP"), ("keys", "Keys & Identities"), ("forwarding", "Port Forwarding"), ("snippets", "Snippets"), ("workspaces", "Workspaces"), ("knownHosts", "Known Hosts"), ("logs", "Logs"), ("hosts", "Hosts")] {
            go("section-\(s)", title)
            if isPhone { sleep(1) }
            picture("Section \(s)")
        }
    }
    func testAddingAHost() {
        press("new-host")
        press("host-address")
        element("host-address").typeText("server.example.org")
        press("host-name")
        element("host-name").typeText("Added by test")
        picture("Host editor")
        button("Save")
        XCTAssertTrue(element("host-Added by test").waitForExistence(timeout: 10))
    }
    func testSettings() {
        go("settings", "Settings")
        #if os(macOS)
        XCTAssertTrue(element("settings-Terminal").waitForExistence(timeout: 10))
        #endif
        for p in ["Appearance", "Terminal", "Themes", "Keyboard", "Shortcuts", "Highlighting", "Files", "Logs", "Security", "Devices", "Assistant", "About", "Sync and Backup"] {
            press("settings-\(p)")
            if isPhone { sleep(1) }
            picture("Settings \(p)")
            if isPhone, p != "Sync and Backup" { app.navigationBars[p].buttons.firstMatch.tap() }
        }
        // A press opens Google's own window at once, which a test leaves alone.
        XCTAssertTrue(element("google").waitForExistence(timeout: 10))
    }
    func testRealTerminal() throws {
        guard app.launchEnvironment["DEMO_PORT"] != nil else { throw XCTSkip("no server") }
        press("host-live")
        button("Trust and Connect")
        // The prompts of bash and zsh end differently, but both name the user.
        waitForScreen(app.launchEnvironment["DEMO_USER"] ?? "$")
        app.typeText("PS1='$ '; clear; echo kode$((40+2))shell\n")
        waitForScreen("kode42shell")
        picture("Terminal")
        app.typeText("cat -v\n")
        sleep(1)
        #if os(macOS)
        app.typeKey(.escape, modifierFlags: [])
        #else
        // The simulator never gets this key from a test, so here it comes from the bar.
        button("esc")
        #endif
        waitForScreen("^[")
        #if os(macOS)
        app.typeKey("c", modifierFlags: .control)
        #else
        let middle = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        middle.press(forDuration: 0.45, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: -60)))
        waitForScreen("^[[A")
        middle.press(forDuration: 0.45, thenDragTo: middle.withOffset(CGVector(dx: 60, dy: 0)))
        waitForScreen("^[[C")
        button("ctrl")
        app.typeText("c")
        waitForScreen("^C")
        XCTAssertFalse(app.buttons["ctrl"].firstMatch.isSelected)
        #endif

        app.typeKey("d", modifierFlags: .command)
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "screen").element(boundBy: 1).waitForExistence(timeout: 10))
        sleep(3)
        app.typeText("PS1='$ '; clear; echo pane$((1+1))\n")
        waitForScreen("pane2")
        picture("Two panes")

        app.typeKey("k", modifierFlags: .command)
        XCTAssertTrue(element("palette-field").waitForExistence(timeout: 5))
        element("palette-field").typeText("web")
        app.typeKey(.downArrow, modifierFlags: [])
        sleep(1)
        picture("Palette")
        #if os(macOS)
        app.typeKey(.escape, modifierFlags: [])
        #else
        app.typeKey(".", modifierFlags: .command)
        #endif
        XCTAssertTrue(element("palette-field").waitForNonExistence(timeout: 5), "the palette is still there")
        app.typeText("echo back$((3+4))\n")
        waitForScreen("back7")
        sleep(1)
        picture("After the palette")
        let screens = app.descendants(matching: .any).matching(identifier: "screen").allElementsBoundByIndex.map { "\($0.label)\n\($0.value ?? "")" }
        let a = XCTAttachment(string: screens.joined(separator: "\n=====\n"))
        (a.name, a.lifetime) = ("Screens", .keepAlways)
        add(a)

        app.typeKey("o", modifierFlags: [.command, .shift])
        sleep(4)
        picture("Files")
        if isPhone { press("back") }
        go("section-hosts", "Hosts")
        XCTAssertTrue(element("host-live").waitForExistence(timeout: 10))

        go("section-logs", "Logs")
        press("log-live")
        XCTAssertTrue(element(isPhone ? "log-text" : "log-screen").waitForExistence(timeout: 10))
        sleep(2)
        picture("Log")
    }
}

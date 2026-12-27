import AppLogic
import SwiftUI

/// Only for a project of the user's own, or when the database is not ready: otherwise signing in is all it takes.
struct FirebaseSetup: View {
    var problem = ""
    var own = false
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var config = ""
    @State private var client = ""
    @State private var picks = false
    @State private var other = false
    @State private var asked = false
    private var status: FirebaseStatus? { app.sync.firebase }
    private var hasClient: Bool { SignIn.client(for: app.sync) != nil }
    var body: some View {
        Panel(title: "Sync with Google", height: 620) {
            GroupedForm {
                if !asked { ProgressView() } else if status == nil || !hasClient || other { project } else if status?.uid.isEmpty != false || app.sync.isShared { signIn } else { rules }
            }
        }
        .task {
            do { try await SignIn.shared.findProject(app) } catch { app.report(error) }
            (asked, other) = (true, own)
        }
    }
    private var console: String { "https://console.firebase.google.com/project/\(status?.project.projectId ?? "_")" }
    @ViewBuilder private var project: some View {
        Section {
            Text("Your vault is kept in a Firebase project of your own. The free plan is enough. Everything is encrypted on this device first, so Google cannot read your hosts, passwords or keys.")
            Hint("Google does see your account, when you sync, how much, how many entries there are, and the names of your devices.")
        }
        Section {
            step(1, "Open the [Firebase console](https://console.firebase.google.com/) and create a project, or open the one that your browser syncs with. You do not need Google Analytics.")
            step(2, "Under Authentication, Sign-in method, switch on Google.")
            step(3, "In the project settings, add an Apple app with the bundle ID below, and download GoogleService-Info.plist.")
            if let id = Bundle.main.bundleIdentifier { LabeledContent("Bundle ID") { HStack { Text(id).font(.callout.monospaced()).textSelection(.enabled); Button("Copy") { Clipboard.text = id } } } }
            Button("Choose GoogleService-Info.plist…") { picks = true }.buttonStyle(.primary)
                .fileImporter(isPresented: $picks, allowedContentTypes: [.propertyList, .item]) { r in
                    app.attempt { try app.sync.setFirebaseProject(plist: try r.get().contents()); other = false }
                }
        }
        if let id = Product.sharedProject, let config = Product.firebaseConfig, status?.project.projectId != id {
            Section { Button("Use \(Product.name)’s Storage Instead") { app.attempt { try app.sync.setFirebaseProject(config); app.sync.googleClient = nil; other = false } } }
        }
        Section("Without the File") {
            if status == nil || other { FormField("firebaseConfig", text: $config, prompt: Text("apiKey: \"…\", projectId: \"…\""), axis: .vertical).lineLimit(3...8).font(.callout.monospaced()).plainTyping() }
            FormField("Google client ID", text: $client, prompt: Text("….apps.googleusercontent.com")).plainTyping()
            Button("Continue") {
                app.attempt {
                    if !config.isEmpty { try app.sync.setFirebaseProject(config) }
                    if !client.isEmpty { app.sync.googleClient = client }
                    other = false
                }
            }
            .disabled(config.isEmpty && (status == nil || other) || client.isEmpty && !hasClient)
        }
    }
    @ViewBuilder private var signIn: some View {
        Section {
            if !problem.isEmpty { Label(problem.prefix(1).uppercased() + problem.dropFirst() + ".", systemImage: "exclamationmark.triangle").foregroundStyle(Look.warn) }
            Text("Sign in with the Google account that your vault should belong to. Use the same one on all your devices.")
            if app.sync.isShared { SharedHint() } else { LabeledContent("Project", value: status?.project.projectId ?? "") }
            GoogleButton {
                try await SignIn.shared.sync(app)
                dismiss()
            }
            .frame(maxWidth: .infinity).padding(.vertical, 6)
            Button(app.sync.isShared ? "Use My Own Firebase Project" : "Another Project") { other = true }
        }
    }
    @ViewBuilder private var rules: some View {
        let text = firestoreRules(account: status?.uid ?? "")
        Section {
            if !problem.isEmpty { Label(problem.prefix(1).uppercased() + problem.dropFirst() + ".", systemImage: "exclamationmark.triangle").foregroundStyle(Look.warn) }
            Text("You are signed in as \(status?.email.isEmpty == false ? status!.email : status?.uid ?? ""), but the database of this project is not ready for that account. This is needed once, not on every device.")
            step(1, "Open [Firestore Database](\(console)/firestore) and create one in production mode, in a region near you.")
            step(2, "Under Rules, replace everything with this text and publish it.")
            ScrollView { Text(text).font(.caption.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }.frame(maxHeight: 180)
            Button("Copy Rules") { Clipboard.text = text }
        }
        Section { WorkButton("Try Again") { try await SignIn.shared.sync(app); dismiss() }.buttonStyle(.primary); Button("Another Project") { other = true } }
    }
    private func step(_ n: Int, _ text: LocalizedStringKey) -> some View { HStack(alignment: .firstTextBaseline, spacing: 10) { Text("\(n).").monospacedDigit().foregroundStyle(Look.textFaint); Text(text) } }
}

private struct SharedHint: View {
    var body: some View {
        Hint("Your vault is encrypted on this device first and then kept in \(Product.name)’s Google Firebase database. Nobody else can open it, neither \(Product.name) nor Google. They do see your email address, when you sync, how much, and the names of your devices. You can delete all of it at any time.")
    }
}

/// Google asks for its own colours and its mark on this button, whatever the app looks like.
struct GoogleButton: View {
    var title = "Sign in with Google"
    let work: () async throws -> Void
    var body: some View {
        WorkButton(work: work) { HStack(spacing: 10) { Image("Google").resizable().frame(width: 18, height: 18).accessibilityHidden(true); Text(title) } }.buttonStyle(GoogleStyle())
    }
}
private struct GoogleStyle: ButtonStyle {
    func makeBody(configuration c: Configuration) -> some View { Shape(isPressed: c.isPressed) { c.label } }
    private struct Shape<L: View>: View {
        let isPressed: Bool
        @ViewBuilder let label: L
        @Environment(\.colorScheme) private var scheme
        @Environment(\.isEnabled) private var isEnabled
        @State private var isOver = false
        #if os(macOS)
        private let height = 36.0
        #else
        private let height = 46.0
        #endif
        var body: some View {
            let dark = scheme == .dark
            let shape = RoundedRectangle(cornerRadius: height * 0.24, style: .continuous)
            label.font(.body.weight(.medium)).foregroundStyle(Color(hex: dark ? "#E3E3E3" : "#1F1F1F")).padding(.horizontal, 16).frame(maxWidth: 300, minHeight: height)
                .background(Color(hex: dark ? "#131314" : "#FFFFFF"), in: shape)
                .overlay { shape.fill((dark ? Color.white : .black).opacity(isPressed ? 0.12 : isOver ? 0.05 : 0)).allowsHitTesting(false) }
                .overlay { shape.strokeBorder(Color(hex: dark ? "#8E918F" : "#747775")).allowsHitTesting(false) }
                .contentShape(shape).opacity(isEnabled ? 1 : 0.6).onHover { isOver = $0 }
        }
    }
}

struct GoogleOffer: View {
    @Environment(AppModel.self) private var app
    @State private var setsUp = false
    @State private var own = false
    @State private var problem = ""
    var body: some View {
        VStack(spacing: 16) {
            HStack(spacing: 14) { ForEach(["laptopcomputer", "ipad", "iphone", "globe"], id: \.self) { Image(systemName: $0) } }.font(.title2.weight(.light)).foregroundStyle(Look.textSoft).accessibilityHidden(true)
            VStack(spacing: 6) {
                Text("Your servers on all your devices").font(.headline)
                Text("Hosts, keys and snippets follow you to your Mac, iPad, iPhone and browser. They are encrypted on this device first, so Google cannot read them.").font(.callout).foregroundStyle(Look.textSoft).frame(maxWidth: 400).fixedSize(horizontal: false, vertical: true)
            }
            .multilineTextAlignment(.center)
            GoogleButton(title: app.sync.firebase?.uid.isEmpty == false ? "Sync with Google" : "Sign in with Google", work: signIn).accessibilityIdentifier("google")
            if Product.sharedProject != nil, app.sync.firebase == nil || app.sync.isShared {
                SharedHint().multilineTextAlignment(.center).frame(maxWidth: 400)
                Button("Use My Own Firebase Project") { (problem, own, setsUp) = ("", true, true) }.buttonStyle(.borderless).font(.callout)
            }
        }
        .frame(maxWidth: .infinity).padding(.vertical, 18)
        .sheet(isPresented: $setsUp) { FirebaseSetup(problem: problem, own: own) }
    }
    private func signIn() async throws {
        try await SignIn.shared.findProject(app)
        (problem, own) = ("", false)
        guard SignIn.client(for: app.sync) != nil else { return setsUp = true }
        do { try await SignIn.shared.sync(app) } catch CoreError.Failed(let message) where app.sync.firebase?.uid.isEmpty == false {
            // Signed in, but the database is not ready.
            problem = message
            setsUp = true
        }
    }
}

struct FirebaseSection: View {
    let status: FirebaseStatus
    @Environment(AppModel.self) private var app
    @State private var stops = false
    @State private var erases = false
    var body: some View {
        Section(app.sync.isShared ? "Account" : "Firebase") {
            LabeledContent(app.sync.isShared ? "Google Account" : "Account", value: status.email.isEmpty ? status.uid : status.email)
            if !app.sync.isShared { LabeledContent("Project", value: status.project.projectId) }
            Button("Sign Out…") { stops = true }
                .confirmationDialog("Stop syncing here?", isPresented: $stops, titleVisibility: .visible) { Button("Sign Out", role: .destructive) { app.attempt { try await app.sync.signOutOfFirebase() } } } message: { Text("Your vault stays on this device and in \(app.sync.isShared ? "\(Product.name)’s storage" : "Firebase"). To sync again, sign in again.") }
            if app.sync.isShared { deleteAccount } else { deleteData }
        }
    }
    private var deleteAccount: some View {
        Button("Delete My Account…", role: .destructive) { erases = true }
            .confirmationDialog("Delete your account?", isPresented: $erases, titleVisibility: .visible) {
                Button("Sign In and Delete", role: .destructive) {
                    app.attempt {
                        try await SignIn.shared.deleteAccount(app.sync)
                        app.report("Your account and everything in it are deleted")
                    }
                }
            } message: { Text("This deletes your vault, your list of devices and your account from \(Product.name)’s storage. Syncing stops on all your devices. What is stored on each device stays there. Sign in with Google once more to confirm.") }
    }
    private var deleteData: some View {
        Button("Delete My Data from Firebase…", role: .destructive) { erases = true }
                .confirmationDialog("Delete your vault from Firebase?", isPresented: $erases, titleVisibility: .visible) { Button("Delete from Firebase", role: .destructive) { app.attempt { try await app.sync.eraseFirebase(); app.report("Deleted from Firebase") } } } message: { Text("Syncing stops on all your devices. What is stored on each device stays there.") }
    }
}

struct JoiningDevice: View {
    let device: WaitingDevice
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var code = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("A New Device Wants to Join", systemImage: "macbook.and.iphone").font(.title3.weight(.semibold))
            Text("**\(device.label)** signed in to your account \(ago(Double(device.at))) and asks for the key of your vault, with all servers and passwords in it. Refuse if this was not you.")
            TextField("Code shown on the new device", text: $code).textFieldStyle(.roundedBorder).font(.title3.monospaced()).plainTyping()
            HStack {
                Button("Later") { dismiss() }
                Spacer()
                WorkButton("Refuse", role: .destructive) { try await app.sync.answer(device, code: nil) }
                WorkButton("Let It In") { try await app.sync.answer(device, code: code); app.report("\(device.label) can open your vault now") }.buttonStyle(.primary).disabled(code.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(24).frame(maxWidth: 460).overlay(alignment: .bottom) { Messages() }
    }
}

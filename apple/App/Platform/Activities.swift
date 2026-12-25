import AppLogic
import SwiftUI
import WidgetKit
#if os(iOS)
import ActivityKit
import BackgroundTasks
#endif

@MainActor
final class Activities {
    static let shared = Activities()
    #if os(iOS)
    private var activity: Activity<SessionsAttributes>?
    private var task = UIBackgroundTaskIdentifier.invalid
    private var state = SessionsAttributes.ContentState(connected: 0, titles: [], progress: nil, paused: false)

    func update(_ app: AppModel) {
        let live = app.sessions.filter { $0.state == .connected }
        set(.init(connected: live.count, titles: live.prefix(4).map(\.title), progress: carried || app.transfers.active.isEmpty ? nil : app.transfers.fraction.map { ($0 * 20).rounded() / 20 }, paused: false))
    }
    private func set(_ new: SessionsAttributes.ContentState) {
        guard new != state else { return }
        state = new
        guard new.connected > 0 || new.progress != nil else {
            if let activity { Task { await activity.end(nil, dismissalPolicy: .immediate) } }
            activity = nil
            return
        }
        if let activity { Task { await activity.update(.init(state: new, staleDate: nil)) } } else if ActivityAuthorizationInfo().areActivitiesEnabled {
            // Only possible while the app is in front, which it is when something connects.
            activity = try? Activity.request(attributes: .init(started: .now), content: .init(state: new, staleDate: nil))
        }
    }
    /// iPadOS 26 lets copies that were started on the screen finish behind it, and shows their progress itself.
    private var carried = false
    func carry(_ app: AppModel) {
        guard #available(iOS 26, *), !carried, let bundle = Bundle.main.bundleIdentifier else { return }
        // Every job needs a name of its own; Info.plist allows all that start like this.
        let id = "\(bundle).transfer.\(UUID().uuidString)"
        let known = BGTaskScheduler.shared.register(forTaskWithIdentifier: id, using: .main) { [weak self] task in
            MainActor.assumeIsolated {
                guard let self, let task = task as? BGContinuedProcessingTask else { return task.setTaskCompleted(success: false) }
                self.follow(task, app)
            }
        }
        guard known else { return }
        let request = BGContinuedProcessingTaskRequest(identifier: id, title: "Copying files", subtitle: "Starting")
        // Without it the copy still runs while the app is on the screen.
        request.strategy = .fail
        carried = (try? BGTaskScheduler.shared.submit(request)) != nil
    }
    @available(iOS 26, *)
    private func follow(_ task: BGContinuedProcessingTask, _ app: AppModel) {
        let work = Task { @MainActor in
            task.progress.totalUnitCount = 1000
            while app.transfers.isBusy, !Task.isCancelled {
                let left = app.transfers.active
                task.progress.completedUnitCount = max(task.progress.completedUnitCount, Int64((app.transfers.fraction ?? 0) * 990))
                task.updateTitle("Copying files", subtitle: left.count == 1 ? left[0].name : "\(left.count) left")
                try? await Task.sleep(for: .seconds(1))
            }
            carried = false
            if !Task.isCancelled { task.progress.completedUnitCount = 1000 }
            task.setTaskCompleted(success: !Task.isCancelled)
            update(app)
        }
        // The person or the system stopped it. Paused copies go on from where they are.
        task.expirationHandler = {
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    app.transfers.active.forEach(app.transfers.pause)
                    work.cancel()
                }
            }
        }
    }
    /// iPadOS gives the app a little time after it left the screen; then the connections pause.
    func enteredBackground(_ app: AppModel) {
        guard task == .invalid, state.connected > 0 || !app.transfers.active.isEmpty else { return }
        task = UIApplication.shared.beginBackgroundTask { [weak self] in
            guard let self else { return }
            var s = self.state
            s.paused = true
            self.set(s)
            self.end()
        }
    }
    func becameActive(_ app: AppModel) {
        end()
        update(app)
    }
    private func end() {
        guard task != .invalid else { return }
        UIApplication.shared.endBackgroundTask(task)
        task = .invalid
    }
    func clean() { for a in Activity<SessionsAttributes>.activities { Task { await a.end(nil, dismissalPolicy: .immediate) } } }
    #else
    func update(_ app: AppModel) {
        let n = app.sessions.filter { $0.dot >= .needsInput }.count
        NSApp.dockTile.badgeLabel = n == 0 ? nil : "\(n)"
    }
    func clean() {}
    #endif
}

@MainActor
enum SharedHosts {
    private static var last: [WidgetHost]?
    static var isOn: Bool {
        get { UserDefaults.standard.bool(forKey: "widgets") }
        set { UserDefaults.standard.set(newValue, forKey: "widgets") }
    }
    static func update(_ app: AppModel) {
        let list = isOn ? app.library.hosts.filter(\.value.favorite).map { WidgetHost(id: $0.id, name: $0.value.title, color: $0.value.settings.colorTag) } : []
        guard list != last, let file = WidgetData.file else { return }
        last = list
        if list.isEmpty { try? FileManager.default.removeItem(at: file) } else { try? JSONEncoder().encode(list).write(to: file, options: .atomic) }
        WidgetCenter.shared.reloadTimelines(ofKind: WidgetData.kind)
    }
}

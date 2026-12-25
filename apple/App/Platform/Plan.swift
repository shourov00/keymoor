import StoreKit

/// The place to decide later what costs money. Nothing does now: `paid` is empty, so every feature is
/// open to everybody and no purchase is ever offered. To sell something, list its features here, add the
/// product to App Store Connect and ask `allows` where the feature starts.
@MainActor @Observable
final class Plan {
    enum Feature: CaseIterable { case sync, sharedVaults, sharedTerminals, assistant, recordings, workspaces }
    static let shared = Plan()
    static let paid: Set<Feature> = []
    static let products = ["pro.monthly", "pro.yearly"]
    private(set) var isActive = false
    func allows(_ f: Feature) -> Bool { isActive || !Self.paid.contains(f) }
    /// Runs as long as the app, so that purchases on other devices arrive.
    func watch() async {
        guard !Self.paid.isEmpty else { return }
        await refresh()
        for await update in Transaction.updates {
            if case .verified(let t) = update { await t.finish() }
            await refresh()
        }
    }
    private func refresh() async {
        var active = false
        for await e in Transaction.currentEntitlements { if case .verified(let t) = e, Self.products.contains(t.productID), t.revocationDate == nil { active = true } }
        isActive = active
    }
}

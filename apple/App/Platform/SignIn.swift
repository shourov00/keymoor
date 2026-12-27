import AppLogic
import AuthenticationServices
import CryptoKit
import SwiftUI

/// Sign in with Apple and with Google. Google works through its web page, so no foreign code runs
/// inside the app.
@MainActor
final class SignIn: NSObject, ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding, ASWebAuthenticationPresentationContextProviding {
    static let shared = SignIn()
    private var waiting: CheckedContinuation<ASAuthorizationAppleIDCredential, Error>?
    private var controller: ASAuthorizationController?
    private var web: ASWebAuthenticationSession?

    static func random() -> String {
        let bytes = SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) }
        return bytes.base64URL
    }
    func apple(_ account: AccountCenter) async throws {
        let nonce = Self.random()
        let request = ASAuthorizationAppleIDProvider().createRequest()
        request.nonce = Data(SHA256.hash(data: Data(nonce.utf8))).map { String(format: "%02x", $0) }.joined()
        let c = ASAuthorizationController(authorizationRequests: [request])
        (c.delegate, c.presentationContextProvider, controller) = (self, self, c)
        defer { controller = nil }
        let credential: ASAuthorizationAppleIDCredential
        do {
            credential = try await withCheckedThrowingContinuation {
                waiting = $0
                c.performRequests()
            }
        } catch let e as ASAuthorizationError where e.code == .canceled { throw CancellationError() }
        guard let token = credential.identityToken else { throw CoreError.Failed(message: "Apple sent no answer") }
        let code = credential.authorizationCode.map { String(decoding: $0, as: UTF8.self) }
        try await account.signIn(.apple, idToken: String(decoding: token, as: UTF8.self), nonce: nonce, code: code)
    }
    /// Apple does not offer it to apps outside the App Store, nor to those signed with a free Apple ID.
    static var hasApple: Bool {
        #if FREE || (os(macOS) && DIRECT)
        false
        #else
        true
        #endif
    }
    static var hasGoogle: Bool { Product.googleClient != nil && Product.googleScheme != nil }
    func google(_ account: AccountCenter) async throws {
        guard let client = Product.googleClient, let scheme = Product.googleScheme else { return }
        let nonce = Self.random()
        try await account.signIn(.google, idToken: try await google(client: client, scheme: scheme, nonce: nonce), nonce: nonce)
    }
    /// The app's own client only works with the app's own project.
    static func client(for sync: SyncCenter) -> String? { sync.googleClient ?? (sync.firebase?.project.projectId == Product.firebaseProject ? Product.googleClient : nil) }
    func firebase(_ sync: SyncCenter) async throws {
        guard let client = Self.client(for: sync), client.hasSuffix(".apps.googleusercontent.com") else { throw CoreError.Failed(message: "The Google client ID of the project is missing") }
        try await sync.signInToFirebase(try await google(client: client, scheme: client.split(separator: ".").reversed().joined(separator: "."), nonce: nil))
    }
    /// Google only deletes an account shortly after a sign-in.
    func deleteAccount(_ sync: SyncCenter) async throws {
        let account = sync.firebase?.uid
        try await firebase(sync)
        guard sync.firebase?.uid == account else {
            try await sync.signOutOfFirebase()
            throw CoreError.Failed(message: "That was another account, so nothing was deleted. Sign in with the right one and try again")
        }
        try await sync.deleteFirebaseAccount()
    }
    /// The project comes with the app. A browser may have told the hub of another one.
    func findProject(_ app: AppModel) async throws {
        guard app.sync.firebase == nil, let c = await app.monitors.firebaseConfig() ?? Product.firebaseConfig else { return }
        try app.sync.setFirebaseProject(c)
    }
    func sync(_ app: AppModel) async throws {
        if app.sync.firebase?.uid.isEmpty != false { try await firebase(app.sync) }
        do { try await app.sync.use(.firebase) } catch CoreError.Login {
            try await firebase(app.sync)
            try await app.sync.use(.firebase)
        }
        // The key may come by itself, from the keychain. If not, another device has to be asked.
        try? await Task.sleep(for: .seconds(3))
        if app.sync.route == .firebase, app.library.vault(personal)?.state == .locked { _ = try? await app.sync.askOtherDevices() }
    }
    private func google(client: String, scheme: String, nonce: String?) async throws -> String {
        let (verifier, state) = (Self.random(), Self.random())
        let back = scheme + ":/signed-in"
        var page = URLComponents(string: "https://accounts.google.com/o/oauth2/v2/auth")!
        page.queryItems = [
            .init(name: "client_id", value: client), .init(name: "redirect_uri", value: back), .init(name: "response_type", value: "code"),
            // Only who it is. The user's own project shows the address, to tell accounts apart.
            .init(name: "scope", value: nonce == nil ? "openid email" : "openid"), .init(name: "state", value: state),
            .init(name: "code_challenge", value: Data(SHA256.hash(data: Data(verifier.utf8))).base64URL), .init(name: "code_challenge_method", value: "S256"),
            .init(name: "prompt", value: "select_account"),
        ]
        if let nonce { page.queryItems?.append(.init(name: "nonce", value: Data(SHA256.hash(data: Data(nonce.utf8))).map { String(format: "%02x", $0) }.joined())) }
        let answer: URL
        do {
            answer = try await withCheckedThrowingContinuation { c in
                // A page that cannot be opened may report that twice, and a second answer would end the app.
                let once = Once()
                let s = ASWebAuthenticationSession(url: page.url!, callbackURLScheme: scheme) { url, error in
                    guard once.first() else { return }
                    if let url { c.resume(returning: url) } else { c.resume(throwing: error ?? CancellationError()) }
                }
                s.presentationContextProvider = self
                web = s
                if !s.start(), once.first() { c.resume(throwing: CoreError.Failed(message: "the sign-in page could not be opened")) }
            }
        } catch let e as ASWebAuthenticationSessionError where e.code == .canceledLogin { throw CancellationError() }
        web = nil
        let items = URLComponents(url: answer, resolvingAgainstBaseURL: false)?.queryItems ?? []
        guard items.first(where: { $0.name == "state" })?.value == state, let code = items.first(where: { $0.name == "code" })?.value else {
            throw CoreError.Failed(message: "Google did not confirm the sign-in")
        }
        var form = URLComponents()
        form.queryItems = [
            .init(name: "client_id", value: client), .init(name: "code", value: code), .init(name: "code_verifier", value: verifier),
            .init(name: "grant_type", value: "authorization_code"), .init(name: "redirect_uri", value: back),
        ]
        var request = URLRequest(url: URL(string: "https://oauth2.googleapis.com/token")!)
        request.httpMethod = "POST"
        request.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        // `+` means a space in forms, and URLComponents leaves it as it is.
        request.httpBody = Data((form.percentEncodedQuery ?? "").replacingOccurrences(of: "+", with: "%2B").utf8)
        struct Tokens: Decodable { let id_token: String }
        let (data, _) = try await URLSession(configuration: .ephemeral).data(for: request)
        guard let t = try? JSONDecoder().decode(Tokens.self, from: data) else { throw CoreError.Failed(message: "Google did not confirm the sign-in") }
        return t.id_token
    }
    func authorizationController(controller: ASAuthorizationController, didCompleteWithAuthorization a: ASAuthorization) {
        if let c = a.credential as? ASAuthorizationAppleIDCredential { waiting?.resume(returning: c) } else { waiting?.resume(throwing: CancellationError()) }
        waiting = nil
    }
    func authorizationController(controller: ASAuthorizationController, didCompleteWithError error: Error) {
        waiting?.resume(throwing: error)
        waiting = nil
    }
    func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor { frontWindow }
    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor { frontWindow }
    private var frontWindow: ASPresentationAnchor {
        #if os(macOS)
        NSApp.keyWindow ?? NSApp.windows.first ?? ASPresentationAnchor()
        #else
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive }?.keyWindow ?? scenes.first?.keyWindow ?? ASPresentationAnchor()
        #endif
    }
}

extension Data {
    var base64URL: String { base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "") }
}

# Sync

Without sync, everything stays on one device. A vault syncs one way or the other, not both.

| | Through your Firebase project | Through iCloud |
|---|---|---|
| Works on | Everything | Mac, iPad, iPhone |
| You need | A Google account, free plan | A paid Apple membership and your own build |
| In the downloads | Yes | No |

## Your own Firebase project

Settings, Sync and Backup leads you through these steps in the app and in the web version:

1. Create a project in the [Firebase console](https://console.firebase.google.com/). Under Authentication, Sign-in method, switch on Google. For the web version, add the name of your hub under Authentication, Settings, Authorized domains. The Windows, Linux and Android apps need `localhost` there, which new projects may not have.
2. Add a web app for the browser, Windows, Linux and Android, and copy its `firebaseConfig`. For Mac, iPad and iPhone, add an Apple app with the bundle ID that the setup shows and download `GoogleService-Info.plist`.
3. Sign in with Google.
4. Create the Firestore database in production mode and publish the rules that the setup shows. **They let in only your account**; without them, others could write into your project.

The free plan is enough. You do not need to enable billing.

After an update that changes `services/firebase/firestore.rules`, publish the rules again. Until then the app syncs, but has no list of devices.

### Another device

It needs the **recovery key**, or a code confirmed on a device that is already in. Keep the recovery key safe: without it and without a device, nobody can get the data back.

### Devices

Settings, Devices lists where you are signed in and when each device was last active. You can sign out one or all others from afar: the database refuses them at once, and they need a code or the recovery key to come back. On request they also erase their vault the next time the app is open there with a connection.

### What Google can see

Your account, when you sync, how many entries there are and how large, the names of your devices and when they were active. It cannot read hosts, passwords, keys or snippets.

## iCloud

Needs a build signed with a paid Apple membership. Run the app once from Xcode with syncing switched on, so that the record types come into being, then deploy the schema to production in the CloudKit Console.

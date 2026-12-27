# Sync

Without sync, everything stays on one device. A vault syncs one way or the other, not both.

| | By signing in | Through your own Firebase project | Through iCloud |
|---|---|---|---|
| Works on | Mac, Windows, Linux, Android, iPad, iPhone | Everything | Mac, iPad, iPhone |
| You need | A Google account | A Google account, a free Firebase project | A paid Apple membership and your own build |
| The encrypted vault is kept in | Our Firebase project | Your Firebase project | Your iCloud |
| In the downloads | Yes, from 0.12.0 | Yes | No |

## Signing in

In Settings, Sync and Backup, press **Sign in with Google**. On the first device you get a **recovery key**: keep it outside the device. On every other device, sign in with the same account and [let it in](#another-device).

Your vault is encrypted on the device before it is sent. Everybody has a place of their own in the database, and its rules let nobody into the place of somebody else. We run the database, and still cannot read a host, password, key or snippet in it, nor give a lost recovery key back to you. [What we and Google can see](#what-can-be-seen)

This is a free service, so it has limits that your own project does not have:

- Changes from other devices arrive when you open the app, and otherwise within two minutes.
- Session logs stay on the device.
- Everybody shares a daily allowance. If it is used up, syncing goes on the next day. Nothing is lost, because every device has the whole vault.

**To delete everything**, press **Delete My Account** in the same place. It asks you to sign in once more, and then deletes the vault, the list of devices and the account at once. What is stored on your devices stays there.

The web version that you run yourself, and apps that you build yourself, know nothing of our project. They ask for one of your own.

## Your own Firebase project

In the downloads, choose **Use my own Firebase project** first. Settings, Sync and Backup leads you through these steps in the app and in the web version:

1. Create a project in the [Firebase console](https://console.firebase.google.com/). Under Authentication, Sign-in method, switch on Google. For the web version, add the name of your hub under Authentication, Settings, Authorized domains. The Windows, Linux and Android apps need `localhost` there, which new projects may not have.
2. Add a web app for the browser, Windows, Linux and Android, and copy its `firebaseConfig`. For Mac, iPad and iPhone, add an Apple app with the bundle ID that the setup shows and download `GoogleService-Info.plist`.
3. Sign in with Google.
4. Create the Firestore database in production mode and publish the rules that the setup shows. **They let in only your account**; without them, others could write into your project.

The free plan is enough. You do not need to enable billing.

After an update that changes `services/firebase/firestore.rules`, publish the rules again. Until then the app syncs, but has no list of devices.

## Another device

It needs the **recovery key**, or a code confirmed on a device that is already in. Keep the recovery key safe: without it and without a device, nobody can get the data back.

## Devices

Settings, Devices lists where you are signed in and when each device was last active. You can sign out one or all others from afar: the database refuses them at once, and they need a code or the recovery key to come back. On request they also erase their vault the next time the app is open there with a connection.

## What can be seen

Whoever runs the Firebase project, and Google, can see your email address, when you sync, how many entries there are and how large, the names of your devices and when they were active. If you sign in to the downloads, we run it; with a project of your own, only you do. Nobody without your key can read hosts, passwords, keys or snippets.

## iCloud

Needs a build signed with a paid Apple membership. Run the app once from Xcode with syncing switched on, so that the record types come into being, then deploy the schema to production in the CloudKit Console.

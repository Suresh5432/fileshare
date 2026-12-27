import { Document } from "../components/Document.jsx";
import { backupDays, supportEmail } from "../lib/site.js";

export default function Privacy() {
  const email = supportEmail();
  return (
    <Document title="Privacy policy">
      <p>
        This policy covers the Sharely apps and the Sharely service at this address.
        Questions go to <a href={`mailto:${email}`}>{email}</a>.
      </p>

      <h2>Your files and notes</h2>
      <p>
        Files, notes, clipboard items and synced folders are encrypted on your device
        before they leave it. The server stores and passes on only the encrypted form
        and has no key to read it, with one exception for web accounts that is described
        below. Transfers between nearby devices go directly from
        one device to the other and never reach the server.
      </p>

      <h2>What the server holds</h2>
      <p>
        An account made on the web has an email address, a username and a
        password. The server holds the address and the username, which you sign
        in with, a value to check the password against and a locked copy of an account
        key. The password itself is not sent to the server. An account made in an app has none
        of these unless you add them. For each account the server also
        holds its devices' public keys and the names you gave the devices, sign-in
        tokens, the encrypted items waiting for your devices or for a share link, with
        their sizes and times, and the account's plan. While a device waits for a
        direct transfer, the server also holds its network addresses.
      </p>
      <p>
        We email codes to confirm your address and to let you set a new password, and
        nothing else. So that a code can bring your account back, the server also holds
        a copy of the account key locked with a key of our own. We use it only when the
        right code is typed, but it means that, for an account with a confirmed email
        address, we could technically open what the account can open. Files shared by
        link are not affected: their key is in the link, which we never receive.
      </p>
      <p>
        You can share a file by link without an account. The server then holds the
        encrypted file, its size and times for up to three days, and counts how much
        your network address has shared for up to a day.
      </p>

      <h2>Logs and limits</h2>
      <p>
        The server uses the network address of a request to limit how often one
        client can call it, and writes operational logs. Logs never contain file
        contents, keys or message text.
      </p>

      <h2>Other services involved</h2>
      <p>
        A direct transfer over the internet may pass through relay servers run by n0,
        the makers of Iroh. They see both devices' network addresses and how much data
        passes, not the content. If wake-ups are on, Google (Android) or Apple (iOS)
        delivers a push message that says only what kind of item is waiting. Codes are
        delivered by an email service, which sees your address and the code. On
        Android, QR codes are scanned by Google Play services. Paid plans, where
        offered, are sold by Google Play, the App Store or Stripe under their own
        terms; Sharely never sees card details.
      </p>

      <h2>People and groups on the web</h2>
      <p>
        If you look for friends among your contacts, the email addresses and phone numbers
        of those you choose are sent to the server to find accounts, and are not kept.
        Others who have your email address can find your username the same way, unless you
        switch that off. The names and keys of links you made are kept, encrypted, in the browser that made them until you sign out there, never on this server. The camera is used only while you scan a QR code. Its pictures, and any picture of a code you choose, never leave the browser. If you connect Google Contacts, this server reads the names, email addresses and phone numbers there once, to show you who is on Sharely. It keeps none of them, and its access ends right after. If you block someone, the server keeps that until you unblock them, and does not tell them. If you add people or groups on the web, the server keeps who is connected to
        whom, and the names and members of groups, so that they are there wherever
        you sign in. People you ask see your username, not your email address. The
        server cannot read the files you send each other. If you make a group public,
        your friends can find its name, your username and how many are in it, and can
        join. Whoever is in a group sees the usernames of the others.
      </p>

      <h2>Chat on the web</h2>
      <p>
        Messages to friends and groups are encrypted for the devices of the people in
        the chat, so the server cannot read them. It keeps who wrote to whom or in
        which group, when, and how far you have read, and deletes messages after 90
        days, or when the friendship or group ends. The people in a chat see how far
        you have read, and friends see when you were last online. You can switch off
        both in the menu of a chat. While you and a friend both have
        your chat open, your browsers connect directly and learn each other&apos;s
        network address. What is listed under the bell,
        the names of files you sent and received and who with, and stickers you make or keep, are kept in your browser, encrypted, until you clear it or sign out. If you allow notifications in your browser, your device
        may show messages on its locked screen.
      </p>

      <h2>Your profile on the web</h2>
      <p>
        The server keeps the picture you choose, and for each file you send or receive
        on the web whether it was sent or received, its size, the time and how long it
        took, so that your profile can show them. It does not keep file names or who
        the other person was: that list is only in your browser, and you can clear it on the Send and Receive pages. You can clear this on your profile. Friends, groups and
        people near you see your picture.
      </p>

      <h2>Sharing nearby on the web</h2>
      <p>
        While the Nearby page, or the Send or Receive screen of your account, is open, or you are connected with someone, the server lists your browser under a made-up
        name, or your username if you are signed in, with a coded form of your network address or room code, so that others
        can find it. People on the same network can then see that name. If you are signed in, it also uses the list of your contacts'
        devices to show you to each other. On Send and Receive you choose whether everyone near you, only your contacts or only
        your friends can see you. This is gone within minutes of closing the
        page. Files are encrypted and sent directly to the other browser where
        possible, which then learns your network address; otherwise they pass through
        this server, encrypted, and are deleted afterwards.
      </p>

      <h2>Crash reports</h2>
      <p>
        Crash reporting is off unless you turn it on in Settings. A report holds the
        app version, the time and the positions in Sharely's code where the failure
        happened. It goes to this server only and is deleted after 30 days.
      </p>

      <h2>No advertising or tracking</h2>
      <p>
        Sharely includes no advertising and no analytics, sells no data and sets no
        tracking cookies. The web pages keep an account's keys in the browser's own
        storage on your device.
      </p>

      <h2>Deleting your data</h2>
      <p>
        Deleting the account in the app's Account tab removes everything the server
        holds for it at once. Without the app, use the{" "}
        <a href="/account/delete">account deletion page</a>. Database backups keep
        deleted data for up to {backupDays()} days and are then deleted. Files you
        received and your contacts stay on your own devices until you remove the app.
      </p>

      <h2>Changes</h2>
      <p>
        If this policy changes, the new version is published at this address.
      </p>
      <p className="note"><a href="/support">Support</a></p>
    </Document>
  );
}

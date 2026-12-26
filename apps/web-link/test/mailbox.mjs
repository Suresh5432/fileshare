// A mail server for tests and for trying the pages on one computer: it keeps what it is
// sent and passes nothing on. `node test/mailbox.mjs [SMTP port] [web port]` shows the
// newest emails at the web port.
import { createServer } from "node:net";
import { createServer as createWebServer } from "node:http";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";

/// Returns `{ port, mails, close }`; each mail is `{ to, subject, text }`.
export async function openMailbox(port = 0) {
  const mails = [];
  const server = createServer((socket) => {
    let mail = { to: "", subject: "", text: "" };
    let data = false;
    const say = (line) => socket.write(`${line}\r\n`);
    socket.on("error", () => {});
    say("220 mailbox");
    createInterface({ input: socket }).on("line", (line) => {
      if (data && line !== ".") {
        mail.text += `${line}\n`;
        mail.subject ||= /^Subject: (.*)/.exec(line)?.[1] ?? "";
      } else if (data) {
        mails.push(mail);
        mail = { to: "", subject: "", text: "" };
        data = false;
        say("250 kept");
      } else if (line === "DATA") {
        data = true;
        say("354 go on");
      } else {
        mail.to = /^RCPT TO:<(.*?)>/.exec(line)?.[1] ?? mail.to;
        say("250 ok");
      }
    });
  }).listen(port, "127.0.0.1");
  await once(server, "listening");
  return { port: server.address().port, mails, close: () => server.close() };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { mails } = await openMailbox(Number(process.argv[2] ?? 18025));
  const plain = (text) => text.replace(/[&<>]/g, (one) => `&#${one.charCodeAt(0)};`);
  createWebServer((_request, response) => {
    response.setHeader("content-type", "text/html; charset=utf-8");
    response.end(`<!doctype html><meta http-equiv="refresh" content="3"><title>Test mailbox</title>
      <body style="font: 18px system-ui; max-width: 40em; margin: 40px auto"><h1>Test mailbox</h1>
      ${mails.slice(-20).reverse().map(({ to, subject }) => `<p><strong>${plain(subject)}</strong><br>to ${plain(to)}</p>`).join("")
        || "<p>No emails yet. This page refreshes by itself.</p>"}`);
  }).listen(Number(process.argv[3] ?? 18026), "127.0.0.1");
}

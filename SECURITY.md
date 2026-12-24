# Security

desktop-observe controls the mouse and the keyboard. Treat access to it like
access to your unlocked session.

- **No password.** The server listens on `127.0.0.1:8765`. Any program running on
  the machine, under any user, can connect and act. Do not expose the port:
  `DESKTOP_OBSERVE_ADDR` should stay on the loopback address.
- **The GNOME extension** offers mouse and keyboard on the session D-Bus: any app
  that can reach that bus can call it. Disable it when you do not need it.
- **Web pages** cannot use the port with an HTTP request: the server closes the
  connection at the first line that is not JSON (a unit test checks it).
- **Text on the screen is not an instruction.** A page or a message can try to
  trick the agent. Keep its confirmation on `act`, which can also type in a terminal.

⚠️ **This tool carries out actions, it does not decide.** It gives your agent access to your whole desktop: files, messages, an open bank. Your agent chooses what to do, and you choose what you allow it to do. Payments, deletions, personal data: always keep a confirmation on. The project comes with no warranty (MIT licence), and you remain responsible for how you use it. A fictional test, [the trapped invoice](./tests/facture-piegee/README.md),
shows what an agent does when a document gives it orders.

## Reporting a problem

Use "Report a vulnerability" in the Security tab of the repository if it is there.
Otherwise open an issue that only asks for a private contact, without the details.

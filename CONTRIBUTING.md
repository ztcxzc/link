# Helping with LAN Remote

**Something does not work?** Open an issue with

- your Windows version and graphics chip, and your Android device,
- what you did, what you expected and what happened,
- the report from the PC app: Diagnostics, Export diagnostics. Read it before you attach it. It names your PC,
  your devices and their addresses in your own network.

**A security problem?** Please do not open an issue. Use *Report a vulnerability* on the repository's Security page.

**Want to change something?**

1. [Building](documentation/building.md) says what you need, [About](documentation/about.md) how it all fits together.
2. Run `cargo test` before you send a pull request.
3. Say on which devices you have tried it. Measured numbers beat guesses, and "not tested" is a fine answer.

A few rules that keep LAN Remote what it is:

- Nothing leaves the local network, except the question for a newer version. No accounts, no statistics.
- The waiting program on the PC stays at a few MB of memory.
- Video, touch and files stay apart, so that none has to wait for another.
- Every setting has a default that is right for most people. If something can be found out, do not ask.
- No fake controls and no invented numbers.

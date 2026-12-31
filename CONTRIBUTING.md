# Helping with LAN Remote

Bug reports, ideas and pull requests are all welcome. How we treat each other is in the [code of conduct](CODE_OF_CONDUCT.md).

**Something does not work?** Open an issue with

- your Windows version and graphics chip, and your Android device,
- what you did, what you expected and what happened,
- the report from the PC app: Diagnostics, Export diagnostics. Read it before you attach it. It names your PC,
  your devices and their addresses in your own network.

**An idea?** Open an issue and say what you want to do, not only how. For anything big, do that before you write code.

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

## License of what you send

LAN Remote is under the GNU General Public License, version 3 only (`GPL-3.0-only`). By opening a pull request you say that

- you wrote it, or have the right to submit it, for example because your employer agrees or its license allows it,
- it may be distributed under GPL-3.0-only, like the rest.

**You keep your copyright.** There is no agreement to sign and nothing to hand over. The [COPYRIGHT](COPYRIGHT) file explains it.
You may add yourself to [AUTHORS.md](AUTHORS.md).

If you bring in work of others, such as a library, a font, an icon or copied code, say so in the pull request. Its license has to be
compatible with GPL-3.0-only. Add it to [THIRD-PARTY.md](THIRD-PARTY.md) and keep its notices. For libraries,
`python tools/third-party.py` does that.

You do not have to send your changes here. The GPL lets you keep your own version. If you pass that on, its
source has to come with it. [BRANDING.md](BRANDING.md) says how to name it.

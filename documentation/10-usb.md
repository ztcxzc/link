# USB devices of the tablet, on the PC

What is plugged into the Android device can appear in Windows as if it were plugged in there. This page says how that works, what
keeps it safe, what Android and Windows do not allow, and what has really been tried.

**State on 2 January 2027: the software is complete on both sides, and the driver has been installed on one PC, but no physical USB device
has been used with it yet.** Nothing below may be read as "works with an iPhone" or "works with a flash drive".
See [what was tried](#what-was-tried).

## How it works

```
USB device -- cable -- Android                                   Windows
                        | kernel (usbfs)                           | the device's usual driver
                        | usbfs.rs: requests to the device         | Windows' USB system
                        | client/usb.rs: order, cancelling         | usbip-win2: USB controller without hardware
                        |                                          | 127.0.0.1, one-time name
                        +------- encrypted connection ------- agent/usb.rs: permission, checks
                                 one for each device
```

1. The user taps *Use on the PC*. Android asks whether LAN Remote may open the device.
2. The tablet opens an encrypted connection for this one device and sends the descriptors the device itself gave.
3. The PC checks them and, the first time, asks its owner.
4. The PC opens an address that only programs on this PC can reach, for one connection, under a random name of 24 letters, and starts
   the driver's own program with it. The driver connects, and Windows finds a new device.
5. From then on every request Windows makes to the device goes to the tablet, is carried out on the real device, and its real
   answer goes back. The answers are not made up or remembered anywhere on the way.

| Part | Where |
|---|---|
| Messages, limits, descriptors, and the check that every answer belongs to a request | [protocol/src/usb.rs](../shared/protocol/src/usb.rs) |
| Order, waiting, cancelling and ending on the tablet | [client/src/usb.rs](../shared/client/src/usb.rs) |
| The requests to Android's kernel | [usbfs.rs](../android-client/native/src/usbfs.rs) |
| Finding devices, Android's permission, staying alive in the background | [Usb.kt](../android-client/app/src/main/java/dev/lanremote/client/Usb.kt) |
| Permission of the PC's owner, the way to the driver | [agent/usb.rs](../windows-host/src/agent/usb.rs) |

## Decisions

**USB/IP as the language.** It is the [documented protocol](https://docs.kernel.org/usb/usbip_protocol.html) of the Linux kernel and
describes single USB requests: number, endpoint, direction, length, setup data, packets, status, cancelling. Our connection carries
its messages unchanged, each in an encrypted envelope, next to a few notes of our own (offer, asking, attached, alive, end).

**An existing driver.** Windows accepts a device without a cable only from a kernel driver, and with Secure Boot only from one Microsoft
has signed. [usbip-win2](https://github.com/vadimgrn/usbip-win2) is such a driver: open source under the BSD 2-Clause license,
maintained, for Windows 10 version 1903 and newer. Writing one of our own would take a company certificate and would add a new way
to crash Windows. The driver is **not part of LAN Remote** and not installed by it. Users get it from its own page, as with
ViGEmBus. Its setup asks for a restart of the PC. Versions before 0.9.8 have known crashes of Windows, and LAN Remote refuses them.

**TCP.** Every byte to a disk has to arrive, once, in order. TCP does that; over UDP all of it would have to be built again. What
TCP does badly is letting everything wait behind one lost packet. That is why each device has a connection of its own, and
picture and input, which go over UDP, never wait for USB. This was decided by reasoning; TCP and UDP were not measured against each other.
The picture is marked as more urgent in the network, USB is not. How much a large copy disturbs a game has not been measured.

**Correct before quick.** Many requests are under way at the same time, but those to one endpoint keep their order. When the tablet's
kernel has no room, requests wait instead of failing. Nothing is sent twice: if the connection breaks, the device is unplugged
in Windows, as if somebody had pulled the cable, and plugged in again when the network is back.

## Limits for one device

| | |
|---|---|
| Largest single transfer | 4 MB |
| Requests under way | 1,024, with 64 MB together |
| Packets in one isochronous request | 1,024 |
| Devices at the same time | 8 |
| Silence until the connection counts as lost | 8 seconds |
| Time for the owner's answer | 45 seconds |

## Security

| Danger | What stands against it |
|---|---|
| A stranger in the network | Only a paired device with the permission to control the PC gets this far. Everything is encrypted, and a repeated or changed message ends the connection |
| A device that pretends to be another, such as a flash drive that types | The PC's owner is asked before the first use, with name and kind. *Always* counts for this tablet, this device and the kinds of interface it had. If it comes back with a keyboard inside, the PC asks again |
| A manipulated tablet that attacks the driver | The PC reads every answer before the driver does. Answers to unknown requests, in the wrong direction, longer than asked for, or given twice end the connection. So do impossible descriptors |
| Too much at once | The limits above, on both sides |
| The PC asks the device for more than it should | The tablet checks each request against the device's own descriptors, and the limits above hold there as well. Within that, a PC that has the device may do with it what any PC could, including erasing it. That is what plugging in means |
| Somebody changes their mind | *Disconnect* on either device works at once. *Revoke* on the PC also forgets the permission. Forgetting a tablet ends all its devices |

**What is left:**

- The address for the driver is on the PC itself and has no password besides its random name. That name is on the command line of the driver's
  program for a moment. A program that already runs on the PC could read it there and take the driver's place. It would gain the use of this
  one device, which programs on that PC mostly have anyway.
- The PC does not know whether a device's name is true. Neither does any other PC.
- A device that Windows has can attack Windows' own drivers as it could with a cable.

### About the driver

LAN Remote has no kernel driver of its own. Of usbip-win2 we have read the parts that decide how we have to talk to it: connecting, requests,
cancelling, unplugging. That is **not a security audit of the driver**, and we do not claim one. What is known:

- It runs in the kernel, so a fault in it can crash Windows. Its author describes version 0.9.8.1 as the result of a code review with
  AI, and warns of possible new faults.
- Its setup also puts a filter driver on the USB hubs the PC really has, and adds a scheduled task that unplugs all lent devices when Windows
  shuts down. So it touches the PC's own USB ports too, even while nothing is lent. Seen in the setup's log of version 0.9.8.1.
- An upgrade of Windows to a new version can remove the driver, although it still appears under Apps. LAN Remote then says that one driver is
  missing. Installing it again and restarting brings it back. Seen once, with the upgrade to Windows 11 26H2.
- By itself it would connect to any USB/IP server, without encryption. LAN Remote only ever points it to this PC.
- Starting `usbip.exe` by hand with another address is possible for anyone who may use the PC. Whoever does not use the feature should not
  install the driver, or should remove it.

## What Android does not allow

An app gets a device through Android's USB service and the kernel's usbfs. That is a lot, but not everything:

| Limit | What it means |
|---|---|
| Ordinary keyboards and mice are hidden from all apps (HID interfaces with the boot protocol) | They cannot be lent. They control the PC anyway, through LAN Remote's own input. Seen on Android 12 |
| Android asks for every device, and again each time it is plugged in | Unless *Connect known devices by themselves* is on and *Always* was ticked |
| An iPhone or phone that changes its USB mode is a new device to Android | Android may ask a second time in the middle of connecting |
| Hubs are not shown to apps | The devices behind a hub appear one by one, the hub does not |
| Cameras need Android's camera permission | The app asks for it |
| Streams of USB 3 (UAS) are not supported | Disks fall back to the older way |
| Power for the device comes from the tablet | A hungry disk needs a hub with its own power supply |
| A reset is possible, but not one that Windows starts itself | The driver does not pass it on |
| Isochronous transfers need the kernel's cooperation and even timing | A network cannot promise that. Expect gaps in sound and video |

The HONOR Pad 9 has one USB 2.0 port. The Android device needs USB host support, which most but not all have.

## Kinds of devices

"Emulated" is a device made by the Linux kernel, on a USB controller that only exists in software, in an Android emulator. It exercises the
app, Android, usbfs, the network and the PC's side, but no cable and not the Windows driver.

| Kind | Transfers | Tests with a simulated device | Emulated | Real hardware |
|---|---|---|---|---|
| Flash drive | Control, bulk | Yes | Reading and writing, every byte compared | **Not tried** |
| Keyboard without boot protocol, other HID | Control, interrupt | Yes | Reports arrive | **Not tried** |
| Serial adapter | Control, bulk, interrupt | In parts | Recognised and set up; no data sent | **Not tried** |
| Keyboard, mouse with boot protocol | | | Hidden by Android | Not possible |
| Webcam, sound | Isochronous | Yes | No | **Not tried** |
| Network adapter | Bulk, interrupt | In parts | No | **Not tried** |
| Several interfaces in one device | | Descriptors only | No | **Not tried** |
| Devices behind a hub | | | No | **Not tried** |
| USB 3 devices | | | No | **Not tried**; the tablet tested with has USB 2.0 |
| iPhone | Control, bulk, interrupt | No | No | **Not tried** |

## What was tried

### With a simulated device and driver

Automated, in [windows-host/tests/usb.rs](../windows-host/tests/usb.rs) and in the protocol's own tests. Real connections and
real encryption, but device and driver are programs, all on one PC.

- Control, bulk, interrupt and isochronous transfers; stalls; order; waiting when there is no room
- 400 races between cancelling a request and its answer: each ends exactly once
- Eight devices at the same time; unplugging; a driver that is missing, old or fails
- Consent: yes, no, no answer, this time only, revoking; and a disk that comes back as a keyboard
- A tablet that cheats, lying descriptors, and 200,000 damaged messages: refused, without a crash
- About 240 MB per second and 50 microseconds for a small request. This only shows that our own code is not the brake. It says nothing
  about a real device in a real network

### With an emulated device in the Android emulator

Android 12 with a Linux kernel, the finished app, and a test program on the PC in the place of the Windows driver
([usb_lab.rs](../windows-host/examples/usb_lab.rs)).

- A virtual disk was read in steps of 64 KB, 256 KB and 1 MB and compared with its image: no wrong byte. Writing was checked too
- Speed 0.2 to 2.5 MB per second, the same as Android's own disk driver reached there. The virtual controller is that slow
- Key presses of a virtual keyboard arrived on the PC. A virtual serial adapter was recognised and set up
- Unplugging during a transfer, plugging in again, and stopping the PC's side for a few seconds: noticed, cleaned up, and shared again.
  After plugging in, Android wanted its permission once more
- Afterwards Android could use the disk itself again

### On physical hardware

Nothing so far.

## iPhone and SideStore

**Not tried. Whether it works is not known.**

What it needs, in this order, and who has to do it:

1. On the PC: the USB/IP driver, and Apple's software with its USB driver and service (iTunes or the Apple Devices app).
2. iPhone to the tablet with a data cable. Android's question, then the PC's question.
3. Windows has to find the iPhone and load Apple's driver. That driver switches the iPhone to another USB configuration, which the tablet
   has to follow. Android may ask again at this point.
4. *Trust this computer* on the iPhone. Only its owner can do that.
5. [iloader](https://iloader.app), the tool SideStore names for Windows, installs SideStore. It needs an Apple Account, which its owner has
   to enter. Then Developer Mode and [SideStore's own steps](https://docs.sidestore.io/docs/installation/install) on the iPhone.

Known risks: some Android devices start charging or reading the iPhone themselves and hold on to it; the change of configuration in
step 3; time limits in Apple's software, which was written for a cable. An iPhone that merely shows up in Windows is no proof.
Step 5 has to succeed.

## Trying it yourself

`cargo run --release --example usb_lab -p lan-remote -- PORT FOLDER` starts a small host that shows what a lent device answers,
without any driver. With `windows` at the end it uses the real driver. `write` also writes to the disk and puts the old content
back; do not use that with a disk that matters.

# Called by name from the native library.
-keep class dev.lanremote.client.Native { *; }
-keep class * implements dev.lanremote.client.SessionEvents { public void on*(...); }
-keep class * implements dev.lanremote.client.FileEvents { public void on*(...); }
-keep class * implements dev.lanremote.client.UsbEvents { public void on*(...); }
-keep class * implements dev.lanremote.client.TestEvents { public void on*(...); }

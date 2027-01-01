# Android packaging

The files here go into the APK that `scripts/android-apk.sh` builds. The script's header
lists its environment variables.

- `AndroidManifest.xml`: the package, permissions and activity. `scripts/android-apk.sh`
  renames the package to `com.alisonjenkins.photon.dev` and sets the label and SDK levels.
- `res/`: the launcher icon, made from the 256 px entry of `photon-iced/assets/photon.ico`.
  - `mipmap-*/ic_launcher.png`: the legacy icon, 48 to 192 px.
  - `drawable-*/ic_launcher_foreground.png`: the adaptive foreground, 108 to 432 px, with the
    mark inside the centre two thirds.
  - `values/colors.xml`: the adaptive background, the navy of the icon.
  - `mipmap-anydpi-v26/ic_launcher.xml`: joins the two for Android 8 and later.
  Regenerate the PNGs from the 256 px entry with ImageMagick: `magick ico[0] -resize`, and for
  the foreground a transparent canvas with the mark resized to two thirds and centred.
- `scripts/android-apk-check.sh <apk>`: checks a built APK against these files and the SDK
  levels, and exits with the number of failures.
- `classes.dex` holds one class, `com.alisonjenkins.photon.CallService`, written by
  `crates/photon-classgen`. Android keeps a call's network and microphone for an app out of sight
  only while such a service runs. It calls
  `Java_com_alisonjenkins_photon_CallService_onStartNative` in `libmain.so`.

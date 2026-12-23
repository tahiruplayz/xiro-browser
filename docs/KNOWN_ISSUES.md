# XIRO Browser: known issues

## Read this first

- **Never run on real Windows.** Everything known about its behaviour comes from
  testing under Wine on Linux.
- **The exe and installer are unsigned.** Windows will warn about an unknown
  publisher.
- The installer's download of a missing WebView2 Runtime has not been tested.

## Behaviour to know about

- Extra pages given on the command line, and start-up pages after the first, load
  only when first selected. Until then their tab shows the address.
- With Microsoft Defender SmartScreen on (the default), an `.exe` download never
  finished under Wine. SmartScreen probably cannot work there (inference), but
  check this on Windows. The switch is under Settings → Privacy and security.
- No extensions, sync or automatic updates.

## Not checked

- Host handle, GDI and USER object leaks (Wine reports zero).
- The full list is in [test results](TEST_RESULTS.md#not-verified).

## Painting problems seen under Wine

These are probably due to how Wine draws windows (inference):

- The top 4 pixels of the window are often black (visible in the screenshots).
  That is where Tauri's invisible resize border lies, and it paints nothing.
  Setting the window's background colour did not cure it.
- After `F11` the page can take up to about 20 seconds to repaint at full width.
- Earlier builds occasionally showed black strips after a pop-up message, an XIRO
  page still displaying the previous web page, and a downloads popup with only its
  heading. None came back after the last fix, in one or two attempts each.

If any of these appear on Windows, treat them as real bugs.

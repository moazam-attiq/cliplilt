# iPhone Shortcuts

ClipLilt uses two Shortcuts, one to send and one to receive.

## Add the ready-made ones

1. On the Mac, choose **Set Up iPhone…** and follow both QR codes.
2. On the page from the second code, tap **Copy**.
3. Tap **Add Send**, and paste the value when the Shortcut asks for it. Do the same with **Add Receive**.

The value is the Mac's address and this iPhone's private token, with a space between them. To connect the same Shortcuts again later, open each one and replace its first text box with a new value.

## Build them by hand

You can also build your own with the separate values under **Fill in your own Shortcuts instead** on the same page.

### Send

1. **Get Clipboard**
2. **Get Text from** Clipboard
3. **Get Contents of URL**
   - URL: the Send address, `https://<mac-name>.local:8765/push`
   - Method: POST
   - Headers: `Authorization` set to the token
   - Request Body: JSON, with one Text field named `text` set to **Text** from step 2
4. **Get Dictionary Value** for the key `error` in **Contents of URL**
5. **If** Dictionary Value **has any value**
   - **Show Alert** with Dictionary Value as the message
6. **End If**

### Receive

1. **Get Contents of URL**
   - URL: the Receive address, `https://<mac-name>.local:8765/pull`
   - Method: GET
   - Headers: `Authorization` set to the token
2. **Get Dictionary Value** for the key `error` in **Contents of URL**
3. **If** Dictionary Value **has any value**
   - **Show Alert** with Dictionary Value as the message
4. **Otherwise**
   - **Get Dictionary Value** for the key `text` in **Contents of URL**
   - **Copy to Clipboard**, using the Dictionary Value for `text`
5. **End If**

The `error` steps matter because Shortcuts treats a refusal from the Mac as a normal reply. Without them, nothing appears when the iPhone is removed or sync is paused.

To test them, tick **Pause** on the Mac and run each Shortcut. Both should show "sync is paused".

## Make new links

The token gives access to your clipboard, so it must never be saved in a shared Shortcut. [build.py](build.py) makes both Shortcuts without one:

1. Run `python3 shortcuts/build.py` on a Mac. Apple signs the files, so it receives a copy.
2. Open both files from `target/shortcuts` and add them. Leave the setup value empty.
3. Open each one's **Shortcut Details**, then **Setup**, and check that the question is listed. It has gone missing once, and adding the file again fixed it.
4. Share each one with **Copy iCloud Link**, and put the links in `crates/core/src/pages/token.html`.

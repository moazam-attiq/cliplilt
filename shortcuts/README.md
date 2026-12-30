# iPhone Shortcuts

ClipLilt uses two Shortcuts, Send and Receive. Both need the values from the setup page, which you open by scanning the second QR code in **Set Up iPhone…** on the Mac.

## Send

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

## Receive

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

## Sharing them

The token gives access to your clipboard, so it must never be saved in a shared Shortcut. Before sharing one as an iCloud link:

1. Duplicate the Shortcut and work on the copy.
2. Clear the URL and the `Authorization` value in the copy.
3. In the copy's details, open Setup and add an import question for each of them.
4. Open the link on another device and check that it asks for both values and shows no token.

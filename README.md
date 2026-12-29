# ClipLilt

Copy text on one device and paste it on another, across Mac, Windows and iPhone, with no shared Apple Account and no cloud server.

**Status:** early development. A Python prototype moves text both ways between an iPhone and a Mac. The Mac menu bar app is next.

- [Blueprint](docs/BLUEPRINT.md): design, API, security and milestones
- [Progress](docs/PROGRESS.md): what is done and what is next

## Try the prototype

On a Mac with Python 3:

```bash
python3 prototype/cliplilt_server.py
```

It prints a Send URL and a Receive URL for two iPhone Shortcuts. Both contain a secret token, so do not share them. Traffic is plain HTTP for now, so use it only on Wi-Fi you trust.

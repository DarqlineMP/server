---
layout: home
title: Documentation
hero:
  text: Run a server. Build a game mode.
  tagline: "Create multiplayer game modes for Grand Theft Auto: San Andreas – The Definitive Edition. Learn how to host a DarqlineMP server, write Lua scripts and use the network protocol."
  actions:
    - theme: brand
      text: Run a server
      link: /start/
    - theme: alt
      text: Write your first resource
      link: /start/first-resource
    - theme: alt
      text: Lua API reference
      link: /api/
features:
  - title: Server authority
    details: The server tracks game state and validates client reports. Learn how your scripts can manage players, vehicles and other elements.
    link: /scripting/elements
    linkText: Elements and ownership
  - title: Game modes are Lua resources
    details: Each resource runs in its own sandboxed Lua VM and uses the dlmp API. Start, stop and reload resources without restarting the server.
    link: /scripting/
    linkText: Scripting overview
  - title: An open protocol
    details: Check packet layouts and compare the bytes your client or server produces with the protocol examples.
    link: /protocol/
    linkText: Protocol
---

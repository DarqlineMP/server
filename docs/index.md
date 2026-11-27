---
layout: home
title: Documentation
hero:
  text: Host a server. Write its game modes.
  tagline: "DarqlineMP is multiplayer for Grand Theft Auto: San Andreas – The Definitive Edition. Learn to run a server, script game modes in Lua and work with the network protocol."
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
  - title: The server owns the game
    details: The server is the source of truth for players, vehicles, weapons, health and the world. Clients render that state and send their own player's input.
    link: /scripting/elements
    linkText: Elements and ownership
  - title: Game modes are Lua resources
    details: Each resource runs in its own sandboxed Lua VM and uses the dlmp API. Start, stop and reload resources without restarting the server.
    link: /scripting/
    linkText: Scripting overview
  - title: An open protocol
    details: Every packet is documented, with golden byte-for-byte examples you can test a bot or another server against.
    link: /protocol/
    linkText: Protocol
---

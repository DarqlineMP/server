# The Studio is a client tool that the editing resource drives with typed data

Status: Accepted (2026-11-29); clarified 2026-12-01: forms gain references, blocks and lines to what they name, scene
groups gain a kind, and a pick names an entity of any kind

## Context

[ADR 0043](0043-edit-session-and-map-documents.md) makes map editing a proposal that the owning resource applies. Until
now the shipped `map_editor` resource drew its own workspace (the Studio: catalog, scene list, inspector) as a web page
in a resource [view](0049-resource-client-files-and-views.md), and the client drew only the camera, the selection and
the gizmo. Two input planes met at the edge of every panel. The page could not see the world: a model could not be
dragged from the catalog onto a surface, and the preview of a hovered model was a real server entity spawned in front of
the camera. Every editing resource would also have to build and maintain its own workspace, and the Studio was missing
from clients that run without the web view.

## Decision

- **The Studio is part of the client.** The client draws the catalog, the scene list, the inspector, the toolbar and the
  hints in its built-in interface, in the server's theme, with or without the web view. A resource cannot restyle the
  Studio; a different tool remains possible as a resource view.
- **The resource remains the editor.** The document, undo history, validation and the right to refuse stay with the
  resource that opened the session, as in ADR 0043. The resource decides what the scene list shows and which fields the
  inspector has; the client draws them.
- **Typed data, not markup.** The resource sends the Studio typed messages on the game connection: the session state
  (map name, saved or not, undo and redo depth, snapping, interior, a hint), pages of scene rows, an inspector form as an
  ordered list of typed fields (number, vector, color, toggle, choice, text) with their limits, and answers to proposals.
  The client sends typed actions back: a field value with the revision it was based on, a selection, a placement, a
  command such as undo or save. The core checks every action against the session and the field it names before the
  resource sees it. The Lua API lives on the edit session.
- **Rules are edited with the same parts.** A map's scenario
  ([ADR 0077](0077-map-scenarios-run-in-the-loading-resource.md)) is edited in the Studio like its entities, so the
  inspector gains three parts that any editing resource can use. A reference names another row; the player picks it in
  the world or in the scene list, and the resource accepts or refuses the pick. A block is a group of fields the player
  removes or moves up and down, and new blocks are added from a list the form offers. A form can also name places in
  the world, and the client draws lines between them. Each scene group says what kind of thing its rows are: the
  client draws each kind with its own icon and color, fixed like the gizmo's axes so a theme cannot make two kinds look
  alike, and shows rules, variables and timers on a tab of their own. The resource still decides every form, and the
  core checks each pick and block action against the last one.
- **Placing is a proposal with a pose.** The player places a catalog entry by clicking the world, by dragging it from
  the catalog, or by a double click that puts it ahead of the camera. The client shows the model under the cursor
  locally and sends the entry and the pose; the resource creates the entity or refuses. Hovering the catalog creates no
  server entity.
- **The client knows the game's models; resources add their own.** The catalog of the game's models (categories, names,
  sizes) ships with the client, and lists only models that the installed game can draw. Models that a resource provides
  appear under the resource's name. A catalog entry is identified by its source and name, and a map document refers to
  a resource's model by name, never by a model number assigned at run time.
- **Previews are rendered by the client.** The client draws catalog previews and the hovered model from the game files
  already installed, or from the resource's client files for its own models. No preview images are distributed or
  downloaded.

## Consequences

- The protocol gains the Studio's messages, and each client-to-server action gets a row in the anti-cheat table. The
  view packets no longer carry the Studio.
- `map_editor` ships no web page and no model list: its client files go away, and its Lua code switches from view
  topics to the Studio API.
- Every editing resource gets the same workspace without writing UI; new field types and new catalog sections are core
  changes.
- Catalog entries without a model the game can draw are not offered, so a map made in the Studio does not contain
  invisible objects by accident. Older maps that contain them still load as before.

## Alternatives considered

- **Keep the Studio a resource page.** The page cannot see the world, so placing by drag, a local placement preview and
  a hover preview without server entities are out of reach; the client without the web view has no Studio.
- **Keep the resource's JSON topics and read them in the client.** It saves rewriting the resource, but turns one
  resource's internal message format into an unwritten protocol, and the client would need a JSON parser in its core.
- **Move the editor into the server.** The resource would lose its document and undo history, against ADR 0043, and a
  game mode could no longer offer editing on its own terms.
- **Ship preview images with the editor.** Around ten thousand models do not fit the limits of resource client files,
  every player would download them, and they would not cover the models of resources.

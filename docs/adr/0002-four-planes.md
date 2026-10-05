# ADR 0002: Four independent planes

Status: accepted architectural boundary. Date: 2026-10-05.

1. Identity/social: future Nostr identities, friends and presence.
2. Signaling: future private invitations and session descriptions.
3. Connectivity: future optional reachability assistance.
4. Game data: the game's or port's own simulation/network protocol.

Milestone 1 implements local launcher control only. It contacts no relay, creates
no keys, steps no simulation and transports no gameplay messages. Network use is
limited to explicitly approved artifact acquisition. Prism's later account and
Minecraft/Java acquisition belongs to its own runtime, requiring the live gate.

A supervised Windows Job owns only the loader and inherited descendants.
SkyCraft asks Explorer to start Prism/Minecraft; those companions are outside
that Job and must never be claimed or killed by process name.

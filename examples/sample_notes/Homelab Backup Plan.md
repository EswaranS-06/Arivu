# Homelab Backup Plan

## 3-2-1 Rule
Keep three copies of important data on two different media types, with at least one encrypted copy stored off-site.

## Weekly Verification
Run `restic check --read-data-subset=5%` every Sunday night to verify repository integrity and catch silent bitrot early.

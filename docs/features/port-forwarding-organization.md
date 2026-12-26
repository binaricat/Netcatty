# Organizing port forwarding rules

In **Vaults > Port forwarding**, use **New group** to create a group. Each
rule can belong to one group and have several tags. For example, put rules in
a group for each environment and tag the database rules in each group with
`database`. Filter by that tag to see databases across environments.

## Choose which rules to start or stop

| Action | Rules affected |
| --- | --- |
| Start or stop on a group header | Matching rules in that group, even if the group is collapsed |
| Toolbar with checked rules | Only the checked rules |
| Toolbar with filters and no checked rules | All matching rules, including those in collapsed groups |
| Toolbar without filters or checked rules | All rules |

Changing a filter clears the selection. When several tags are selected, a
rule matches any of them. Other filters narrow the results further.

Check multiple rules to move them to a group, add or remove tags, or delete
them. On narrow layouts, open **More** to find these actions. Deleting a
group moves its rules to **Ungrouped** and keeps running tunnels connected.

## Restore an order

The sort menu remembers the last choice on this device. To reorder rules
by dragging, choose manual order, clear filters and deselect all rules.
In grouped view, drag within a group to reorder or onto another group
header to move a rule. Switching to another sort keeps the manual order.

Group definitions, rule assignments and tags are included in vault backups
and cloud sync. Grouped view, collapsed groups and the selected sort stay
local. Searching temporarily expands matching groups. Clearing the search
and filters restores the previous collapsed groups.

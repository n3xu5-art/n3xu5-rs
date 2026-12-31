# Reserved names

Nova asked for this on 2026-12-30: "pre-preserve & give yourself and me access to all the essential handles imagineable
that could be misleading as admin or systemic if a rogue user had them".

A handle is also a mail address and a web address: `support@n3xu5.art` and `support.n3xu5.art`. If a member has such a
name, other members can believe that this member is an admin. Thus nobody can take these names.

## The list

The list is `crates/core/reserved-names.txt`. A person can edit it without knowledge of code. It has five sections:

| Section | A word there stops | Example |
| --- | --- | --- |
| `[anywhere]` | each name that contains it | `n3xu5fan` |
| `[parts]` | the word alone, and as one part of a name | `admin-bob`, `AdminBob` |
| `[words]` | the word alone, and beside other words of the list | `support-team`, `supportteam` |
| `[addresses]` | the word alone | `office` |
| `[beside]` | nothing by itself | `desk`, in `support-desk` |

The program also finds look-alikes (`crates/core/src/reserved.rs`). It knows numbers for letters, `rn` for `m`, and a large
I for a small l. It also knows marks between letters, the plural, and numbers at the end. `adm1n`, `m0deration` and `h-e-l-p` are refused.
Names such as `adminton`, `rooty`, `jean-claude` and `modesto` stay free. The tests have more examples.

**The cost.** Some usual words are refused too, such as `apple`, `guide` and `nova`. The person chooses another name.

**What it does not do.** Handles have only the letters a to z, numbers, `-` and `_`, so letters of other alphabets cannot
look like them. The names of groups, projects and sites are not checked. A group is not an address for mail.

## Members who have such a name already

They keep it. This command shows them, and changes nothing. Nova decides about each one:

```bash
n3x user reserved --db /data/n3xu5.db
```

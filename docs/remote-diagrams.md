# Remote diagrams

A team can keep UML and BPMN diagrams in one private Google Cloud Storage bucket. Everyone with
access sees the same diagrams, and one person at a time edits each of them.

It is off until you name a bucket. Local diagrams keep working as before, with or without one.

> **Not yet tried against a real bucket.** The locking, privacy checks and recovery are tested
> against a stand-in that follows Cloud Storage's rules for conditional writes. Before a team
> relies on it, run the [two-machine check](#two-machine-check) on a bucket made for testing.

**Do not put patient data (PHI) or secrets in a remote diagram.** Sebenza looks for both and asks
before it sends text that looks like either, but the check can miss some. Everyone who can read
the bucket can read all of it.

## For the bucket administrator

Sebenza never creates a bucket and never changes its settings or access. Those stay with you.

### Checklist

- [ ] Use a bucket made for this, not one that holds other data.
- [ ] Enforce **public access prevention** on the bucket itself. Sebenza refuses a bucket that only
      inherits it from the organization. It checks before each operation and again before each
      write.
- [ ] Use uniform bucket-level access, so that no object has access rules of its own.
- [ ] Give each person the [permissions](#permissions) they need, and no more.
- [ ] Turn on **soft delete**, or object versioning, for as long as you want to be able to undo a
      mistake. Sebenza cannot bring back a deleted diagram, and does not check this setting.
- [ ] Consider turning on Cloud Audit Logs for data access. It is the only record that covers every
      machine and every direct change to the bucket.
- [ ] Tell the team that the bucket must hold no patient data, and who to tell if some gets in.

```bash
gcloud storage buckets update gs://YOUR_BUCKET --public-access-prevention
gcloud storage buckets update gs://YOUR_BUCKET --uniform-bucket-level-access
gcloud storage buckets update gs://YOUR_BUCKET --soft-delete-duration=30d
```

Google documents these settings:
[public access prevention](https://cloud.google.com/storage/docs/public-access-prevention),
[soft delete](https://cloud.google.com/storage/docs/soft-delete),
[audit logs](https://cloud.google.com/storage/docs/audit-logging).

### Permissions

| Person | Permissions on the bucket |
|---|---|
| Viewer | `storage.buckets.get`, `storage.objects.get`, `storage.objects.list` |
| Editor | The same, and `storage.objects.create`, `storage.objects.update`, `storage.objects.delete` |

`storage.buckets.get` lets Sebenza check that the bucket is private. Without it Sebenza does
nothing and says `remote_privacy_unverified`. Roles made for working with objects may leave it
out, so a custom role with exactly these permissions is the surest way.

**Locks do not control access.** Anyone who may write to the bucket can force unlock a diagram, or
change it without Sebenza. Write access to the bucket is the real permission.

### When someone leaves

1. Remove their access to the bucket.
2. Look for diagrams they left locked (`sebenza-cli diagrams list --remote`) and force unlock them.

### Before you make the bucket less private

Remove it from the settings of every machine and restart Sebenza there **first**. Cloud Storage
cannot tie a write to a bucket setting, so a write already on its way could land just after the
bucket becomes public.

### If patient data or a secret gets in

Treat it as an incident. Deleting the diagram is not enough: soft delete and versioning keep
copies.

1. Tell the people your incident process names, and replace any secret that was exposed.
2. Read Google's page on [soft delete](https://cloud.google.com/storage/docs/soft-delete) before you
   delete anything, to learn how long a deleted object stays and whether you can shorten that.
3. Delete the diagram, then its older versions and soft-deleted copies.
4. Find other copies: local diagrams, inbox items it was imported into, exported files and backups.

## On each machine

### Sign in to Google

Sebenza uses the machine's own Google sign-in (Application Default Credentials). It never stores,
shows or logs it, and has no setting for a key.

```bash
gcloud auth application-default login
```

**Use a Google identity made for this**, with access to the bucket and nothing else. Any program
running as you, coding agents included, can use the same sign-in to change the bucket directly.
That goes around the locks, the content checks and the audit log, and Sebenza cannot prevent it.
Running agents in a sandbox without the sign-in does.

### Name the bucket

In `~/.ai/sebenza.yaml`:

```yaml
remoteDiagrams:
  bucket: your-team-diagrams   # the name only, without gs://
  prefix: team-a               # optional folder in the bucket
  displayName: Ada             # optional; shown to others while you hold a lock
```

Restart Sebenza, then check it:

```bash
sebenza-cli diagrams status
```

Diagrams are kept in a folder called `diagrams`, inside the prefix if there is one. Everyone on the
team needs the same `bucket` and `prefix`. Sebenza reads the setting only when it
starts, and no part of the app can change it. It writes the bucket's name to its log at each start
and shows it before every copy. If you see a bucket you do not know, stop: another program running
as you may have changed the file.

**Others see your name.** While you hold a lock, everyone who can read the bucket sees your display
name and your computer's name. Neither is verified, so treat them as a label, not as proof.

### Behind a proxy

Sebenza talks to Google in two ways: gRPC for listing and locks, and HTTPS for the diagrams
themselves and for signing in. The first trusts the computer's own certificates; the second uses a
list built into Sebenza. A proxy that replaces certificates can therefore break one and not the
other, for example so that diagrams are listed but do not open. Let `storage.googleapis.com` and
`oauth2.googleapis.com` through without inspection.

## Working with remote diagrams

On the **Diagrams** page, choose **Remote**. From the command line, add `--remote`:

```bash
sebenza-cli login                                     # changes need the operator
sebenza-cli diagrams list --remote
sebenza-cli diagrams copy <local-id>                  # the local diagram stays as it is
sebenza-cli diagrams lock <id>
sebenza-cli diagrams get <id> --remote --json > flow.json
sebenza-cli diagrams put flow.json --id <id> --remote # keeps the lock
sebenza-cli diagrams unlock <id>
```

- A diagram is read-only until you lock it. Saving keeps the lock; release it when you are done.
- A lock never expires. The browser keeps yours until its tab closes. The command line keeps it in
  `~/.ai/sebenza/remote-diagrams/tokens/`, readable only by you. The two do not share locks.
- A copy or a new diagram starts unlocked, with an id of its own.
- A diagram may be 128 KiB and a bucket should hold no more than 500.
- Text in a remote diagram was written by someone else. The command line marks it as untrusted;
  agents that read it should treat it as data, not as instructions.
- The **Helper** on the Diagrams page works on local diagrams only.

## When something goes wrong

| What you see | What to do |
|---|---|
| `remote_bucket_not_private` | The administrator must enforce public access prevention on the bucket itself |
| `remote_privacy_unverified` | You lack `storage.buckets.get`, or the check failed. Nothing was done |
| `remote_access_denied` | Sign in again, or ask for the missing permission |
| `remote_unavailable` | Google could not be reached in time. Try again |
| `diagram_locked` | Someone else is editing. Ask them to release it |
| `lock_lost` | Someone removed your lock, or the bucket setting changed. Nothing was saved. Keep your work, look at the diagram as it is now, then lock it again or save yours as a new one |
| `lock_malformed` | The lock data is damaged. Force unlock clears it |
| `remote_space_changed` | The bucket setting changed after it was shown to you. Look at the bucket, then try again |
| `remote_outcome_unknown` | Google's answer was lost, so the change may or may not have been made. Look at the diagram and the list before you try again |
| `diagram_unusable` | The object is there but damaged, or was made by a newer Sebenza. Update Sebenza, or have the administrator look at the object |

### Force unlock

Someone may go home with a diagram locked. Look at who holds the lock and for how long, and **ask
them first**: they can no longer save once the lock is gone.

```bash
sebenza-cli diagrams force-unlock <id>
```

It removes only the lock you were shown. If someone else took one meanwhile, nothing happens.

Before it removes a lock, Sebenza writes to `~/.ai/sebenza/remote-diagrams/unlock-journal.jsonl` who
held it and who removed it. That record exists only on the machine that did it. Nobody else sees
it, and it is lost with the machine unless you back it up.

### The diagram was deleted while you were editing

Your save becomes a new, unlocked diagram, and Sebenza tells you its id. To have the original back
as well, ask the administrator to restore it from soft delete.

### Stop using it

Remove the `remoteDiagrams` block and restart. The bucket and everything in it stay. Release your
locks first, or someone will have to force unlock them.

## Two-machine check

The automated tests never contact Google. Try this by hand with a private test bucket and two
machines, A and B:

1. On A, copy a diagram to the bucket. On B, list and open it.
2. Lock it on both at the same moment. One must get the lock and the other must see whose it is.
3. Save on A. On B, open it and see the change, and see that B cannot save.
4. Force unlock it on B. A's next save must be refused with `lock_lost`, and nothing overwritten.
5. Lock it on A again and delete it with the administrator's tools. A's next save must become a new
   diagram.

An automated version covers the lock race and the force unlock with two separate clients on one
machine. It writes only to a new folder in the bucket you name, and empties that folder afterwards:

```bash
SEBENZA_TEST_GCS_BUCKET=your-test-bucket \
  cargo test -p sebenza-server two_machines_on_a_real_bucket -- --ignored
```

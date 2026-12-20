"""Event, product anchors, actual state and its accessible equivalent."""
import json
from instrument import HOME
EXTRA="""install.ready|Installation choice|Setup & recovery|Decision|System|2|60
install.done|Installation complete|Setup & recovery|Completion|System|1|60
install.failed|Installation interrupted|Setup & recovery|Interruption|System|2|30
app.removed|App removed|Setup & recovery|Separation|System|1|10
recovery.ready|Recovery options|Setup & recovery|Decision|System|2|60
update.failed|Update failed|Setup & recovery|Interruption|System|2|60
backup.failed|Backup failed|Storage & sharing|Interruption|Notifications|2|120
storage.low|Storage low|Storage & sharing|Attention|System|2|900
sync.conflict|Conflicting changes|Storage & sharing|Decision|Notifications|2|60
sync.restored|Sync restored|Storage & sharing|Restoration|Notifications|1|120
pair.done|Device paired|Storage & sharing|Binding|System|1|30
access.anchor|Locate focus|Accessibility|Orientation|Interaction|1|1
access.on|Assistance enabled|Accessibility|Binding|Interaction|1|3
access.off|Assistance disabled|Accessibility|Separation|Interaction|1|3
capture|Screenshot saved|Interaction|Completion|Interaction|0|3
permission.revoked|Permission revoked|Trust & recovery|Separation|System|2|10
suspend|Entering sleep|Session|Departure|System|1|30"""
MAPPING="""startup|K01 S01|The desktop is ready after a cold start.|Show the ready desktop and announce the session once.
shutdown|S04|The system accepted shutdown and work is safe.|Show shutdown status. Never delay power off.
welcome|S01|First-use setup is ready for input.|Name the first step and expose its controls.
signin|S01 S02|The authenticated desktop is available.|Expose the active session privately.
lock|S02|The lock has taken effect.|Show a locked state without private content.
unlock|S02|Authentication succeeded and the session is accessible.|Restore context and announce access privately.
wake|S05|The display has resumed.|Expose the actual lock state. Wake does not grant access.
confirm|U03|The control recorded the choice.|Name the choice. Report the task outcome separately.
cancel|U03|Cancellation was confirmed.|Show any partial changes and safe next action.
select|U02|An explicit selection changed.|Mark the selected object and expose its selected state.
toggle.on|S03 U05|The setting is now on.|Expose the switch name and checked state.
toggle.off|S03 U05|The setting is now off.|Expose the switch name and unchecked state.
drop|U02|The destination accepted a drop. Transfer may still fail.|Name the destination and show progress independently.
complete|U03|The entire operation completed and has no more specific cue.|Show a labelled result and relevant action.
unavailable|U03|A request cannot start.|Explain the prerequisite beside the control.
notice|U03|An eligible notification became visible.|Present an accessible notification with privacy filters.
message|U03|A permitted message arrived.|Update the unread count without reading private content aloud.
reminder|U03|A scheduled reminder is due.|Show time, dismiss and snooze actions.
timer|U03|A user timer expired.|Keep a dismissible timer result with an accessible label.
important|U03|A prioritised item arrived.|Mark its priority in words and offer review.
urgent|U03 B04|The system confirmed a time-sensitive hazard.|Keep a trusted persistent alert with cause and safe action.
permission|K03 N04|A trusted decision prompt is actually visible.|Name the requester and scope with allow and deny controls.
denied|K03|Policy refused the requested access.|Describe the blocked action and permitted next step.
auth.failed|S02 B04|Authentication did not complete.|Offer a generic private retry. Do not reveal account existence.
security|B02 B04|A trusted security warning requires review.|Keep the verified warning and protective action visible.
error|U03|A recoverable operation stopped.|Explain the cause and offer retry or cancellation.
recovered|B03 O04|The requested recovery finished and its result was verified.|Show the restored state and verification result.
device.connected|H01 H03|A device is ready after enumeration.|Name the ready device and available action.
device.disconnected|H01 H03|A stable device detached.|Show removal status and any separate unsafe-removal warning.
network.connected|N01|The network link became stable.|Show link status and internet reachability separately.
network.disconnected|N01|The network link went down.|Show offline state and reconnection options.
charge.started|S05|Power flow into the battery was confirmed.|Show charging state with a text label.
charge.stopped|S05|Charging ended.|Show actual charge status including a full battery if confirmed.
battery.low|S05|Charge crossed the configured low threshold.|Show remaining power and how to connect a charger.
battery.critical|S05|Power reached the critical threshold.|Show a persistent save-work alert and the proposed power action.
file.done|O01 A01|All file changes were committed.|Show the count and destination with an open action.
file.failed|O04 U03|A file operation failed or completed only partly.|List exceptions privately and preserve retry options.
backup.done|O06|The backup checkpoint was verified.|Show the checkpoint and verification time.
update.done|B03|The update was committed after any required trial.|Show the active version and result.
focus.on|S03 U03|Focus is active.|Show its state, exceptions and end time.
focus.off|S03 U03|Focus ended without replay.|Show the summary silently.
autopilot|S03|Settings Autopilot needs an explicit decision.|Show the proposal, scope, undo plan and choice in Settings.
install.ready|R03 A11|An installer awaits a necessary decision.|Name the pending step and present safe choices.
install.done|R03 A11|The installer verified and committed the requested installation.|Show scope, version and next step. Do not imply a successful boot.
install.failed|R03 A11|An installation stopped without full success.|Show the current state and safe recovery options.
app.removed|A12|App removal was committed.|Show what remains and any retained data.
recovery.ready|R03 O04|The recovery environment is ready for input.|Name the options and consequences before confirmation.
update.failed|B03|The update failed verification or rolled back.|Show the current active version and retry path.
backup.failed|O06|The backup or verification failed.|Show the last known verified checkpoint and retry path.
storage.low|O02 O04|The volume crossed a low-space threshold.|Identify the affected volume privately and offer space management.
sync.conflict|P03|Two incompatible changes require a decision.|Keep both versions and expose the comparison controls.
sync.restored|P03|The backlog reconciled and no conflict remains.|Show the last successful sync time and state.
pair.done|P05|Both devices completed authorised pairing.|Show the paired device privately with revocation controls.
access.anchor|U05|The user requested the current focus location.|Highlight the focus ring and expose the control name and role once.
access.on|U05|The requested assistive feature became active.|Expose the feature name and state. Yield to assistive speech.
access.off|U05|The requested assistive feature was disabled.|Expose the feature name, state and restore shortcut.
capture|A09|The screenshot was saved.|Show a privacy-safe status and open action.
permission.revoked|K03 N04|Revocation is enforced.|Identify the revoked scope and show remaining grants.
suspend|S05|The power manager committed to entering sleep.|Show the sleep transition. Do not imply successful resume."""

def catalogue():
    old=json.loads((HOME/'reference/inventory.json').read_text())
    assert len(old)==42
    rows={x['id']:{k:x[k] for k in ('id','name','group','meaning','volume','default','priority','repeat_s')} for x in old}
    for l in EXTRA.splitlines():
        key,name,group,meaning,category,p,r=l.split('|')
        assert key not in rows
        rows[key]=dict(id=key,name=name,group=group,meaning=meaning,volume=category,default='off',priority=int(p),repeat_s=int(r),origin='extension')
    for l in MAPPING.splitlines():
        key,req,text,access=l.split('|')
        e=rows[key]
        assert 'text' not in e
        e.setdefault('origin','inventory')
        e.update(requirements=['FR-'+s for s in req.split()],text=text,equivalent=access,
                 focus='allow' if key in ('timer','urgent','battery.critical','security') else 'suppress',
                 reduced=key in ('timer','urgent','battery.critical','security','battery.low'),
                 expiry_ms=300 if e['priority']==0 else 1500 if e['priority']>=3 else 750,
                 interrupt='higher only, no queue',fallback='visual + accessible state')
    assert all(x.get('equivalent') for x in rows.values())
    return list(rows.values())

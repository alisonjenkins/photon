//! The contract of [`ShareApi`]: a share starts, shows, changes its audio and stops, and a
//! stream share waits for its picture.

use super::calls::CallSubject;
use super::{Contract, Failures, expect_eq};
use crate::calls::{Call, Joined};
use crate::ringing::CallKind;
use crate::share::{ShareApi, ShareFlow, SharePromptVm, ShareVm, SharedAudio, SharedVideo};
use crate::share_cut::{ShareCut, SharePart, ShareSends};

/// A call core that can share, plus what a suite needs that the contract cannot say.
///
/// The subject's platform picks a source as soon as a screen share is asked for, and offers
/// more than one audio choice for it.
pub trait ShareSubject: CallSubject + ShareApi {}

/// Run the checks every `ShareApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn share_contract<S: ShareSubject>(make: impl Fn() -> S) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<S: ShareSubject>() -> Contract<S> {
    Contract::new("share")
        .check("a_new_call_shares_nothing", shares_nothing)
        .check("a_screen_share_shows_until_stopped", screen_share_shows)
        .check("a_sound_is_shared_without_a_picture", sound_alone)
        .check("a_second_camera_is_shared_like_a_screen", second_camera)
        .check("a_part_share_sends_nothing_until_it_is_marked", part_waits)
        .check("the_next_audio_changes_what_the_share_carries", next_audio)
        .check("follow_active_tab_shows_on_the_share", follow_tab_shows)
        .check("a_paused_share_says_so_and_the_next_one_runs", pause_shows)
        .check(
            "a_stream_share_waits_for_its_picture_until_stopped",
            stream_waits,
        )
}

fn joined<S: ShareSubject>(subject: &S) -> Result<Call<Joined>, String> {
    let session = subject.signed_in();
    subject
        .block_on(subject.join(&session, subject.idle_call(), subject.room(0), CallKind::Video))
        .map_err(|failed| format!("the join failed: {}", failed.failure))
}

fn live_share<S: ShareSubject>(subject: &S) -> Result<ShareVm, String> {
    subject
        .call()
        .snapshot()
        .local_share
        .clone()
        .ok_or_else(|| "no share is shown".to_owned())
}

fn shares_nothing<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let _call = joined(subject)?;
    let vm = subject.call().snapshot();
    expect_eq("local share", &vm.local_share, &None)?;
    expect_eq("share prompt", &vm.share_prompt, &None)
}

fn screen_share_shows<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.start_screen_share(&call);
    subject.settle();
    live_share(subject)?;
    subject.stop_share(&call);
    subject.settle();
    expect_eq(
        "local share after stopping",
        &subject.call().snapshot().local_share,
        &None,
    )
}

fn second_camera<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.list_devices(&call);
    subject.settle();
    let cameras = subject.call().snapshot().share_cameras.clone();
    let camera = cameras.last().ok_or("no camera to share is listed")?;
    subject.share_camera(&call, camera);
    subject.settle();
    let share = live_share(subject)?;
    let name = Arc::clone(&camera.label);
    expect_eq("shared picture", &share.video, &SharedVideo::Camera { name })?;
    expect_eq("shared audio", &share.audio, &SharedAudio::None)?;
    subject.stop_share(&call);
    subject.settle();
    expect_eq(
        "local share after stopping",
        &subject.call().snapshot().local_share,
        &None,
    )
}

fn sound_alone<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.list_share_sounds(&call);
    subject.settle();
    let sounds = subject.call().snapshot().share_sounds.clone();
    let sound = sounds
        .as_deref()
        .and_then(<[_]>::first)
        .ok_or("no sound to share is listed")?;
    subject.share_sound(&call, sound);
    subject.settle();
    let share = live_share(subject)?;
    expect_eq("shared picture", &share.video, &SharedVideo::SoundOnly)?;
    if share.audio == SharedAudio::None {
        return Err("a share of sound carries no audio".to_owned());
    }
    subject.stop_share(&call);
    subject.settle();
    expect_eq(
        "local share after stopping",
        &subject.call().snapshot().local_share,
        &None,
    )
}

fn part_waits<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    let shows = |sends, choosing| {
        subject.settle();
        expect_eq(
            "what goes out",
            &live_share(subject)?.cut,
            &ShareCut { sends, choosing },
        )
    };
    let half = ShareSends::Part(SharePart::LEFT_HALF);
    subject.start_part_share(&call);
    shows(ShareSends::Nothing, true)?;
    subject.send_share_part(&call, Some(SharePart::LEFT_HALF));
    shows(half, false)?;
    subject.choose_share_part(&call, true);
    shows(half, true)?;
    subject.choose_share_part(&call, false);
    shows(half, false)?;
    subject.send_share_part(&call, None);
    shows(ShareSends::Whole, false)?;

    subject.send_share_part(&call, Some(SharePart::LEFT_HALF));
    subject.stop_share(&call);
    subject.start_screen_share(&call);
    shows(ShareSends::Whole, false)
}

fn next_audio<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.start_screen_share(&call);
    subject.settle();
    let before = live_share(subject)?;
    expect_eq("audio can change", &before.audio_can_change, &true)?;
    subject.next_share_audio(&call);
    subject.settle();
    let after = live_share(subject)?;
    if after.audio == before.audio {
        return Err(format!(
            "the share still carries {:?} after asking for the next audio",
            before.audio
        ));
    }
    Ok(())
}

fn pause_shows<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.set_share_paused(&call, true);
    subject.start_screen_share(&call);
    subject.settle();
    expect_eq("paused at the start", &live_share(subject)?.flow, &ShareFlow::Running)?;
    subject.set_share_paused(&call, true);
    subject.settle();
    expect_eq("paused", &live_share(subject)?.flow, &ShareFlow::Paused)?;
    subject.set_share_paused(&call, false);
    subject.settle();
    expect_eq("resumed", &live_share(subject)?.flow, &ShareFlow::Running)?;
    subject.set_share_paused(&call, true);
    subject.stop_share(&call);
    subject.start_screen_share(&call);
    subject.settle();
    expect_eq("the next share", &live_share(subject)?.flow, &ShareFlow::Running)
}

fn follow_tab_shows<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.start_screen_share(&call);
    subject.set_follow_active_tab(&call, true);
    subject.settle();
    expect_eq(
        "follow active tab",
        &live_share(subject)?.follow_active_tab,
        &true,
    )?;
    subject.set_follow_active_tab(&call, false);
    subject.settle();
    expect_eq(
        "follow active tab",
        &live_share(subject)?.follow_active_tab,
        &false,
    )
}

fn stream_waits<S: ShareSubject>(subject: &S) -> Result<(), String> {
    let call = joined(subject)?;
    subject.start_stream_share(&call);
    subject.settle();
    let vm = subject.call().snapshot();
    expect_eq("local share", &vm.local_share, &None)?;
    expect_eq(
        "share prompt",
        &vm.share_prompt,
        &Some(SharePromptVm::WaitingForStream),
    )?;
    subject.stop_share(&call);
    subject.settle();
    expect_eq(
        "share prompt after stopping",
        &subject.call().snapshot().share_prompt,
        &None,
    )
}

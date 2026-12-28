//! What the player's animation events ask the emitter to play (IsoGameCharacter.OnAnimEvent_PlaySound and the state
//! handlers of zombie.ai.states). The controller only notes them, in order: its RNG draws stay those of a client
//! without sound, and the host with sound plays the notes (`PlayerSounds::play_cue`).

/// A sound of the player that waits for the host.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundCue {
    /// triggerMusicIntensityEvent(id)
    Music(&'static str),
    /// getEmitter().playSoundImpl(file, null)
    Play(String),
    /// playerVoiceSound(suffix); `restart`: SwipeStatePlayer.OnAnimEvent_PlayerVoiceSoundAlways stops it first
    Voice { suffix: String, restart: bool },
    /// SwipeStatePlayer.OnAnimEvent_PlaySwingSoundAlways: the weapon's getSoundByID(id), else its swing sound
    Swing(String),
    /// OnAnimEvent_PlayClickSound / WeaponEmptyCheck: the weapon's click sound
    Click,
    /// ISReloadWeaponAction.onShoot: the weapon's attack loop, else its swing sound
    Shoot,
    /// PlayFenceSound of ClimbOverFenceState
    FenceLow {
        file: String,
        start: (i32, i32, i32),
        end: (i32, i32, i32),
    },
    /// PlayTripSound of ClimbOverFenceState
    Trip {
        file: String,
        start: (i32, i32, i32),
        end: (i32, i32, i32),
    },
    /// PlayFenceSound of ClimbOverWallState
    FenceHigh {
        file: String,
        start: (i32, i32, i32),
        end: (i32, i32, i32),
    },
    /// PlayWindowSound of ClimbThroughWindowState: TripObstacleType WINDOW
    Window(String),
    /// PlayCollideSound of CollideWithWallState: at Sprint, TripObstacleType COLLIDE_WITH_WALL
    Collide(String),
    /// BumpedState.enter of a fall: "TripOverObstacle", TripObstacleType TREE or ZOMBIE
    BumpFall { tree: bool },
    /// SmashWindowState.enter: "AttackShove" with a ranged weapon, else the weapon's swing sound
    SmashSwing,
    /// stopPlayerVoiceSound(suffix)
    StopVoice(String),
    /// The `self.sound` of a timed action: playSound(file), stopped by the next one or by None
    Action(Option<String>),
    /// getSquare():playSound(file) of an adjacent object
    Square { file: String, at: (i32, i32, i32) },
}

/// The notes and the animation variables "PlayerVoiceSound" and "PlayedSwingSound" that keep a sound to one an
/// action. The states clear them when they exit; here they go with the state and the attack (`key`).
#[derive(Clone, Debug, Default)]
pub struct SoundCues {
    pub cues: Vec<SoundCue>,
    key: u32,
    voice: bool,
    swing: bool,
    action: bool,
}

impl SoundCues {
    pub fn push(&mut self, cue: SoundCue) {
        self.cues.push(cue);
    }

    /// playSound(file)
    pub fn play(&mut self, file: &str) {
        self.push(SoundCue::Play(file.to_string()));
    }

    /// The timed action starts its sound, or ends with it
    pub fn action(&mut self, file: Option<&str>) {
        if std::mem::replace(&mut self.action, file.is_some()) || file.is_some() {
            self.push(SoundCue::Action(file.map(str::to_string)));
        }
    }

    /// playerVoiceSound(suffix), whatever the variable says
    pub fn voice_always(&mut self, suffix: &str) {
        self.push(SoundCue::Voice {
            suffix: suffix.to_string(),
            restart: false,
        });
    }

    /// The state or attack the next events belong to
    pub fn enter(&mut self, key: u32) {
        if self.key != key {
            self.key = key;
            self.voice = false;
            self.swing = false;
        }
    }

    /// PlayerVoiceSound: once while the variable is set
    pub fn voice(&mut self, suffix: &str, restart: bool) {
        if !std::mem::replace(&mut self.voice, true) {
            self.push(SoundCue::Voice {
                suffix: suffix.to_string(),
                restart,
            });
        }
    }

    /// PlaySwingSound: once while the variable is set
    pub fn swing(&mut self, id: &str) {
        if !std::mem::replace(&mut self.swing, true) {
            self.push(SoundCue::Swing(id.to_string()));
        }
    }
}

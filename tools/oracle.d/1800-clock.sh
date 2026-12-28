# clock: zombie.ui.Clock.render (the in-game wristwatch) with a recording SpriteRenderer, over the menu's startup, for a
# fixed list of scenarios (clock size, 24 h, date format, celsius, time, date, digital, alarm, clock player + air
# temperature): the TextureDraws it queues, original vs the Rust port (zombie::ui::clock)
if sel clock && gl_agent clock; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case clock ClockDrawProbe shared client; jvm_agent=; fi

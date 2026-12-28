# menudraw: luagame's menu (same probe configuration and cut), then one UIManager.render: the TextureDraws it queues
if sel menudraw && gl_agent menudraw; then jvm_agent="$HERE_J/target/original-probe/glchecks.jar"; game_case menudraw MenuDrawProbe shared client; jvm_agent=; jvm_extra=; fi

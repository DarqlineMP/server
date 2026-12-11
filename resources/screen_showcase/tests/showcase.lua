-- The resource starts only when its screens and pages pass the server's checks, so each test here also checks them.

test("/lead puts a player in the lead on the scoreboard", function(w)
    local p = w:join("Alice")
    p:command("/lead Bob")
    assert_eq(p:last_message(), "The board shows Bob in the lead.")
end)

test("/headline sends the news a headline", function(w)
    local p = w:join("Alice")
    p:command("/headline Screens work")
    assert_eq(p:last_message(), "The news shows the headline.")
end)

test("/screens brings the player to the square", function(w)
    local p = w:join("Alice")
    p:command("/screens")
    local x, y = p:position()
    assert_near(x, 1479.0, 0.5)
    assert_near(y, -1618.0, 0.5)
end)

test("/camera back and /citycam place the cameras", function(w)
    local p = w:join("Alice")
    p:command("/camera back")
    assert_eq(p:last_message(), "The square's camera is back over the scoreboards.")
    p:command("/citycam off")
    assert_eq(p:last_message(), "The city camera is off.")
end)

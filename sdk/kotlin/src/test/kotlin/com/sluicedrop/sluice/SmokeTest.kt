package com.sluicedrop.sluice

import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

// Runs the generated Kotlin against the host build of the same library the AAR carries.
class SmokeTest {
    @Test
    fun theVersionIsSemver() {
        assertTrue(version(), Regex("""\d+\.\d+\.\d+.*""").matches(version()))
    }

    @Test
    fun aBadTicketThrowsAPolicyError() {
        Sluice(Config()).use { client ->
            assertThrows(SluiceException.Policy::class.java) {
                client.receive("not a ticket", ".")
            }
        }
    }
}

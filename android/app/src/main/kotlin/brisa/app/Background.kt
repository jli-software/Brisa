package brisa.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.SystemClock
import android.util.Log
import androidx.core.content.edit
import brisa.core.Brisa
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlin.coroutines.coroutineContext

private const val JOB = 1
private const val HOUR_MS = 3_600_000L

/** Android ends a job after ten minutes; before that it stops by itself. */
private const val AT_MOST_MS = 8 * 60_000L

/** Rounds of image work: „Start“ has its pictures at once. */
private const val PICTURES = 4

/**
 * Fetches and prepares now and then while nobody looks, so that Brisa opens
 * with a finished wall. Android picks the moment: only on Wi-Fi, never with
 * a low battery; nothing keeps running in between.
 */
class Background : JobService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var work: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        work = scope.launch {
            try {
                prepare((application as App).brisa)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Throwable) {
                Log.w("Brisa", "background", e)
            }
            jobFinished(params, false)
        }
        return true
    }

    /** The Wi-Fi is gone or the time is up: the rest comes the next time. */
    override fun onStopJob(params: JobParameters): Boolean {
        work?.cancel()
        return false
    }

    private suspend fun prepare(brisa: Brisa) {
        val end = SystemClock.elapsedRealtime() + AT_MOST_MS
        if (brisa.refresh(onlyDue = true).offline) return
        // What other devices prepared already is not asked again.
        sync(brisa)
        var changed = false
        while (SystemClock.elapsedRealtime() < end) {
            coroutineContext.ensureActive()
            val round = brisa.think(null)
            changed = changed || round.changed
            if (!round.more) break
        }
        for (round in 1..PICTURES) {
            coroutineContext.ensureActive()
            if (SystemClock.elapsedRealtime() > end || !brisa.loadImages().more) break
        }
        if (changed) sync(brisa)
    }

    private fun sync(brisa: Brisa) {
        val info = brisa.syncInfo()
        if (info.on && !info.asking) brisa.syncNow()
    }

    companion object {
        /** Hours between two rounds; 0 is off. */
        val CHOICES = listOf(0, 1, 3)
        private const val HOURS = "background_hours"

        private fun kept(context: Context) = context.getSharedPreferences("app", Context.MODE_PRIVATE)

        fun hours(context: Context): Int = kept(context).getInt(HOURS, 3)

        fun choose(context: Context, hours: Int) {
            kept(context).edit { putInt(HOURS, hours) }
            plan(context)
        }

        /** Tells Android; what is planned already stays, or it would start over. */
        fun plan(context: Context) {
            val jobs = context.getSystemService(JobScheduler::class.java)
            val every = hours(context) * HOUR_MS
            if (every == 0L) return jobs.cancel(JOB)
            if (jobs.getPendingJob(JOB)?.intervalMillis == every) return
            jobs.schedule(
                JobInfo.Builder(JOB, ComponentName(context, Background::class.java))
                    .setPeriodic(every)
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED)
                    .setRequiresBatteryNotLow(true)
                    .setPersisted(true)
                    .build(),
            )
        }
    }
}

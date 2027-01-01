/** Finds how fine the picture may be, so that it stays smooth on any device. */

/** A picture that took longer than this was not smooth. */
const SLOW_STEP = 1 / 40;
/** So many seconds of slow pictures are too many. */
const PATIENCE = 1.2;
/** So long every simpler picture gets to show what it is worth. */
const TRIAL = 2.5;
/** What counts as better: fewer slow pictures, or at least more pictures. */
const FEWER_SLOW = 0.6;
const LESS_TIME = 0.88;
/** After this long without trouble a finer picture gets a chance. Every failure doubles it. */
const FIRST_WAIT = 12;
const LONGEST_WAIT = 400;
/** Trouble this soon after a finer picture comes from that picture. */
const SOON = 20;

interface Measure { usual: number; trouble: number }

export class Effort {
  /** The usual time of a picture, and the part of the time that goes into slow ones. */
  private now: Measure = { usual: 1 / 60, trouble: 0 };
  private slow = 0;
  private calm = 0;
  private wait = FIRST_WAIT;
  private trial: { from: number; before: Measure; left: number } | null = null;
  /** As long as this lasts, simpler pictures are known to be of no use. */
  private vain = 0;
  private finerSince = Infinity;

  /** 0 is the finest picture and `last` the simplest. */
  constructor(private readonly last: number, public level = 0) {}

  /** Takes the time since the last picture and tells how fine the next one should be. */
  after(gone: number): number {
    // Nobody saw the water in between.
    if (gone > 0.5) return this.level;
    const late = gone > SLOW_STEP, share = Math.min(1, gone / 1.2);
    this.now.usual += (gone - this.now.usual) * share;
    this.now.trouble += ((late ? 1 : 0) - this.now.trouble) * share;
    this.slow = Math.max(0, this.slow + (late ? gone : -gone * 0.5));
    this.calm = this.now.trouble < 0.08 ? this.calm + gone : 0;
    this.vain = Math.max(0, this.vain - gone);
    this.finerSince += gone;
    if (this.trial) this.weigh(this.trial, gone);
    else if (this.slow >= PATIENCE) this.simpler();
    else if (this.level > 0 && this.calm >= this.wait) {
      this.turnTo(this.level - 1);
      this.finerSince = 0;
    }
    return this.level;
  }

  private simpler(): void {
    this.slow = 0;
    if (this.level >= this.last) return;
    if (this.finerSince < SOON) {
      this.finerSince = Infinity;
      this.waitLonger();
      this.turnTo(this.level + 1);
    } else if (this.vain === 0) {
      this.trial = { from: this.level, before: { ...this.now }, left: TRIAL };
      this.turnTo(this.level + 1);
    }
  }

  /** Something else, such as music on the same graphics chip, may be what slows the device. */
  private weigh(trial: NonNullable<Effort['trial']>, gone: number): void {
    trial.left -= gone;
    if (trial.left > 0) return;
    const { before, from } = trial;
    if (this.now.trouble < before.trouble * FEWER_SLOW || this.now.usual < before.usual * LESS_TIME) this.trial = null;
    else if (this.level < this.last) {
      trial.left = TRIAL;
      this.turnTo(this.level + 1);
    } else {
      this.trial = null;
      this.vain = this.wait;
      this.waitLonger();
      this.turnTo(from);
    }
  }

  private waitLonger(): void {
    this.wait = Math.min(LONGEST_WAIT, this.wait * 2);
  }

  private turnTo(level: number): void {
    this.level = level;
    this.slow = 0;
    this.calm = 0;
  }
}

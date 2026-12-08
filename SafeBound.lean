import Std

set_option warningAsError true

/-!
The pruning bound of `maxcut::safe_bound` is valid (weak LP duality in integers).

Columns are the edges `es`; `c` is the objective, `x` any point with `l ≤ x ≤ u`
on every column. Each row is `(a, b, y)`: the inequality `a·x ≤ b` with multiplier
`y ≥ 0`. Folding the rows into the reduced costs `d = c − Σ y a` gives

`c·x ≤ Σ y b + Σ_e max(d_e l_e, d_e u_e)`.

`safe_bound` evaluates this with `c` scaled by `S = 2^20` and integer `y` (duals rounded
to multiples of `2^-20`), then floors the result divided by `S`. `floor_bound` shows that
floor is still an upper bound on the integer objective. Assumptions about the Rust side:
the rows are exactly the LP's odd-cycle inequalities, which every cut satisfies
(`OddCycle.lean`), and node fixings enter as `l = u`.
-/

namespace SafeBound

def dot : List Nat → (Nat → Int) → (Nat → Int) → Int
  | [], _, _ => 0
  | e :: es, c, x => c e * x e + dot es c x

def boxMax : List Nat → (Nat → Int) → (Nat → Int) → (Nat → Int) → Int
  | [], _, _, _ => 0
  | e :: es, d, l, u => max (d e * l e) (d e * u e) + boxMax es d l u

/-- `Σ y b + boxMax (c − Σ y a)`, folding one row at a time. -/
def bound (es : List Nat) (l u : Nat → Int) : (Nat → Int) → List ((Nat → Int) × Int × Int) → Int
  | c, [] => boxMax es c l u
  | c, (a, b, y) :: rows => y * b + bound es l u (fun e => c e - y * a e) rows

private theorem box (es : List Nat) (d x l u : Nat → Int)
    (hx : ∀ e ∈ es, l e ≤ x e ∧ x e ≤ u e) : dot es d x ≤ boxMax es d l u := by
  induction es with
  | nil => simp [dot, boxMax]
  | cons e es ih =>
    simp only [dot, boxMax]
    have rest := ih (fun f hf => hx f (List.mem_cons_of_mem e hf))
    obtain ⟨hl, hu⟩ := hx e (List.mem_cons_self ..)
    have term : d e * x e ≤ max (d e * l e) (d e * u e) := by
      by_cases hd : 0 ≤ d e
      · exact Int.le_trans (Int.mul_le_mul_of_nonneg_left hu hd) (Int.le_max_right _ _)
      · exact Int.le_trans (Int.mul_le_mul_of_nonpos_left (by omega) hl) (Int.le_max_left _ _)
    omega

private theorem split (es : List Nat) (c a x : Nat → Int) (y : Int) :
    dot es c x = dot es (fun e => c e - y * a e) x + y * dot es a x := by
  induction es with
  | nil => simp [dot]
  | cons e es ih =>
    simp only [dot, ih, Int.sub_mul, Int.mul_add, Int.mul_assoc]
    omega

/-- Weak duality: the folded bound exceeds the objective of every feasible `x`. -/
theorem weak_duality (es : List Nat) (c x l u : Nat → Int)
    (rows : List ((Nat → Int) × Int × Int))
    (hx : ∀ e ∈ es, l e ≤ x e ∧ x e ≤ u e)
    (hrows : ∀ r ∈ rows, 0 ≤ r.2.2 ∧ dot es r.1 x ≤ r.2.1) :
    dot es c x ≤ bound es l u c rows := by
  induction rows generalizing c with
  | nil => exact box es c x l u hx
  | cons r rows ih =>
    obtain ⟨a, b, y⟩ := r
    obtain ⟨hy, hab⟩ := hrows (a, b, y) (List.mem_cons_self ..)
    have rest := ih (fun e => c e - y * a e) (fun r hr => hrows r (List.mem_cons_of_mem _ hr))
    have scaled : y * dot es a x ≤ y * b := Int.mul_le_mul_of_nonneg_left hab hy
    rw [split es c a x y]
    simp only [bound]
    generalize y * dot es a x = p at *
    omega

/-- Flooring a bound on `S · objective` by `S > 0` bounds the integer objective. -/
theorem floor_bound (v total S : Int) (hS : 0 < S) (h : S * v ≤ total) : v ≤ total / S :=
  Int.le_ediv_of_mul_le hS (by rw [Int.mul_comm]; exact h)

/-- If every objective value is a multiple of `g > 0`, a bound `B` tightens to
`g ⌊B / g⌋` (`maxcut::granule`). -/
theorem granular_bound (v B g k : Int) (hg : 0 < g) (hv : v = g * k) (h : v ≤ B) :
    v ≤ g * (B / g) := by
  have : k ≤ B / g := floor_bound k B g hg (hv ▸ h)
  rw [hv]
  exact Int.mul_le_mul_of_nonneg_left this (by omega)

#print axioms weak_duality
#print axioms floor_bound
#print axioms granular_bound

end SafeBound

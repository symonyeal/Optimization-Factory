import Std

set_option warningAsError true

/-!
Every cut satisfies the odd-cycle inequalities (Barahona & Mahjoub 1986).

A cycle visits vertices with sides `a :: rest` and returns to `a`; edge `i` is cut when
its endpoints lie on different sides. For `Q` given as one flag per edge with an odd
number of flags set, `x(Q) − x(C∖Q) ≤ |Q| − 1`. This is the inequality
`branch::cut_loop` adds to the LP (`maxcut::Cut`, coefficient `+1` on `Q`, `−1` off it,
right-hand side `|Q| − 1`). Assumption: the Rust graph is simple, so a cycle's edges
are distinct and the list of flags matches the list of edges.
-/

namespace OddCycle

/-- `true` iff an odd number of entries are `true`. -/
def parity : List Bool → Bool
  | [] => false
  | b :: t => b != parity t

/-- Cut indicators of consecutive pairs along a walk with vertex sides `l`. -/
def cuts : List Bool → List Bool
  | a :: b :: t => (a != b) :: cuts (b :: t)
  | _ => []

/-- `x(Q) − x(C∖Q)`: `+1` per cut edge in `Q`, `−1` per cut edge outside it. -/
def signed : List Bool → List Bool → Int
  | q :: qs, x :: xs => (if x then (if q then 1 else -1) else 0) + signed qs xs
  | _, _ => 0

/-- Cut edges in `Q`, cut edges outside `Q`, and `|Q|`. -/
def inQ : List Bool → List Bool → Nat
  | q :: qs, x :: xs => (if q && x then 1 else 0) + inQ qs xs
  | _, _ => 0

def outQ : List Bool → List Bool → Nat
  | q :: qs, x :: xs => (if !q && x then 1 else 0) + outQ qs xs
  | _, _ => 0

def size : List Bool → Nat
  | [] => 0
  | q :: qs => (if q then 1 else 0) + size qs

private theorem parity_cuts (a : Bool) (t : List Bool) :
    parity (cuts (a :: t)) = (a != (a :: t).getLast (by simp)) := by
  induction t generalizing a with
  | nil => simp [cuts, parity]
  | cons b t ih =>
    simp only [cuts, parity, ih b, List.getLast_cons_cons]
    generalize (b :: t).getLast _ = z
    cases a <;> cases b <;> cases z <;> rfl

/-- A closed walk crosses the cut an even number of times. -/
theorem cuts_even (a : Bool) (rest : List Bool) : parity (cuts (a :: (rest ++ [a]))) = false := by
  rw [parity_cuts]
  have last : (a :: (rest ++ [a])).getLast (by simp) = a := by
    rw [List.getLast_cons (by simp)]
    simp
  rw [last]
  cases a <;> rfl

private theorem counts (q x : List Bool) (h : q.length = x.length) :
    signed q x = (inQ q x : Int) - outQ q x ∧ inQ q x ≤ size q ∧
      (inQ q x + outQ q x) % 2 = (if parity x then 1 else 0) ∧
      size q % 2 = (if parity q then 1 else 0) := by
  induction q generalizing x with
  | nil =>
    cases x with
    | nil => simp [signed, inQ, outQ, size, parity]
    | cons _ _ => simp at h
  | cons q qs ih =>
    cases x with
    | nil => simp at h
    | cons x xs =>
      obtain ⟨h1, h2, h3, h4⟩ := ih xs (by simpa using h)
      simp only [signed, inQ, outQ, size, parity]
      cases q <;> cases x <;> by_cases hp : parity xs = true <;>
        by_cases hq : parity qs = true <;> simp [hp, hq] at h3 h4 ⊢ <;> omega

/-- The odd-cycle inequality holds for every cut. -/
theorem odd_cycle_valid (a : Bool) (rest q : List Bool)
    (hlen : q.length = (cuts (a :: (rest ++ [a]))).length) (hodd : parity q = true) :
    signed q (cuts (a :: (rest ++ [a]))) ≤ (size q : Int) - 1 := by
  obtain ⟨h1, h2, h3, h4⟩ := counts q _ hlen
  rw [cuts_even] at h3
  rw [hodd] at h4
  simp at h3 h4
  omega

#print axioms odd_cycle_valid

end OddCycle

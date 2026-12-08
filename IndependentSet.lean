import Std

set_option warningAsError true

namespace IndependentSet

abbrev Edge := Nat × Nat

def conflicts (s : List Nat) (e : Edge) : Bool :=
  s.contains e.1 && s.contains e.2

def energy (edges : List Edge) (s : List Nat) (penalty : Int) : Int :=
  -(s.length : Int) + penalty * (edges.countP (conflicts s) : Int)

private theorem countP_strict_of_witness {xs : List α} {p q : α → Bool}
    (mono : ∀ x, p x → q x) (h : ∃ x ∈ xs, q x ∧ ¬p x) :
    xs.countP p < xs.countP q := by
  induction xs with
  | nil => simp at h
  | cons x xs ih =>
    obtain ⟨y, hy, hq, hp⟩ := h
    rcases List.mem_cons.mp hy with rfl | ht
    · rw [List.countP_cons_of_neg hp, List.countP_cons_of_pos hq]
      exact Nat.lt_succ_of_le (List.countP_mono_left (fun z _ hz => mono z hz))
    · have tail := ih ⟨y, ht, hq, hp⟩
      by_cases px : p x
      · rw [List.countP_cons_of_pos px, List.countP_cons_of_pos (mono x px)]
        omega
      · rw [List.countP_cons_of_neg px]
        by_cases qx : q x
        · rw [List.countP_cons_of_pos qx]
          omega
        · rwa [List.countP_cons_of_neg qx]

/-- Deleting one endpoint of a violated edge improves the energy for integer λ > 1. -/
theorem erase_improves {edges : List Edge} {s : List Nat} {e : Edge} {penalty : Int}
    (hs : s.Nodup) (he : e ∈ edges) (hu : e.1 ∈ s) (hv : e.2 ∈ s)
    (hpenalty : 1 < penalty) :
    energy edges (s.erase e.1) penalty < energy edges s penalty := by
  have mono : ∀ f, conflicts (s.erase e.1) f → conflicts s f := by
    intro f hf
    simp only [conflicts, Bool.and_eq_true, List.contains_iff_mem] at hf ⊢
    exact ⟨List.mem_of_mem_erase hf.1, List.mem_of_mem_erase hf.2⟩
  have hconflicts : (edges.countP (conflicts (s.erase e.1)) : Int) + 1 ≤
      (edges.countP (conflicts s) : Int) := by
    have h := countP_strict_of_witness mono
      ⟨e, he, by simp [conflicts, hu, hv], by simp [conflicts, hs.not_mem_erase]⟩
    omega
  have hcost := Int.mul_le_mul_of_nonneg_left hconflicts (by omega : 0 ≤ penalty)
  rw [Int.mul_add, Int.mul_one] at hcost
  have hsize := List.length_erase_of_mem hu
  have hpos : 0 < s.length := List.length_pos_of_mem hu
  unfold energy
  omega

def Independent (edges : List Edge) (s : List Nat) : Prop :=
  ∀ e ∈ edges, ¬(e.1 ∈ s ∧ e.2 ∈ s)

private theorem energy_independent {edges : List Edge} {s : List Nat}
    (hs : Independent edges s) (penalty : Int) :
    energy edges s penalty = -(s.length : Int) := by
  have h : edges.countP (conflicts s) = 0 := by
    apply List.countP_eq_zero.mpr
    intro e he hc
    exact hs e he (by simpa [conflicts] using hc)
  simp [energy, h]

/-- A global energy minimizer among subsets of vertices is a maximum independent set. -/
theorem minimizer_is_maximum_independent_set {vertices s : List Nat} {edges : List Edge}
    {penalty : Int} (hs : s.Nodup) (hsub : s ⊆ vertices) (hpenalty : 1 < penalty)
    (hmin : ∀ t : List Nat, t.Nodup → t ⊆ vertices → energy edges s penalty ≤ energy edges t penalty) :
    Independent edges s ∧
      ∀ t : List Nat, t.Nodup → t ⊆ vertices → Independent edges t → t.length ≤ s.length := by
  have hIndependent : Independent edges s := by
    intro e he h
    have hlower := erase_improves hs he h.1 h.2 hpenalty
    have hupper := hmin (s.erase e.1) (hs.erase e.1) (fun _ hv => hsub (List.erase_subset hv))
    omega
  refine ⟨hIndependent, ?_⟩
  intro t ht htsub hind
  have h := hmin t ht htsub
  rw [energy_independent hIndependent, energy_independent hind] at h
  omega

#print axioms erase_improves
#print axioms minimizer_is_maximum_independent_set

end IndependentSet

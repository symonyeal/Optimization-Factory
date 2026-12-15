| Section | Toffolis | Share | Conditioned | Qubits |
| --- | ---: | ---: | ---: | ---: |
| (unmarked) | 0 | 0.0% | 0 | 1,793 |
| gf_iadd | 0 | 0.0% | 0 | 1,767 |
| initial_shift | 30,912 | 0.5% | 0 | 1,816 |
| forward_eea | 2,109,450 | 36.8% | 0 | 1,893 |
| chien_forney_mbuc | 1,444,737 | 25.2% | 1,437,345 | 1,876 |
| reverse_eea | 2,109,450 | 36.8% | 0 | 1,893 |
| uncompute_initial_shift | 30,912 | 0.5% | 0 | 1,828 |

| Section | Block | Calls | Toffolis | Share | Toffolis per call |
| --- | --- | ---: | ---: | ---: | ---: |
| forward_eea | eea_step | 222 | 2,109,450 | 36.8% | 9,502.0 |
| forward_eea | multiply_and_add_or_sub | 222 | 1,613,222 | 28.2% | 7,266.8 |
| forward_eea | sweep_positions | 222 | 1,436,954 | 25.1% | 6,472.8 |
| forward_eea | c_gf_mul | 16,204 | 1,215,300 | 21.2% | 75.0 |
| forward_eea | gf_mul | 18,868 | 1,188,684 | 20.8% | 63.0 |
| forward_eea | shift_b_array_right | 222 | 237,376 | 4.1% | 1,069.3 |
| forward_eea | c_gf_iadd | 16,648 | 199,776 | 3.5% | 12.0 |
| forward_eea | swap_a_and_b | 222 | 198,246 | 3.5% | 893.0 |
| forward_eea | quotient_div | 444 | 173,160 | 3.0% | 390.0 |
| forward_eea | gf_div | 444 | 167,832 | 2.9% | 378.0 |
| forward_eea | gf_inverse_chain | 444 | 139,860 | 2.4% | 315.0 |
| forward_eea | unary_iteration | 98,318 | 102,978 | 1.8% | 1.0 |
| chien_forney_mbuc | forney_step | 4,095 | 1,437,345 | 25.1% | 351.0 |
| chien_forney_mbuc | gf_inverse_chain | 4,095 | 1,289,925 | 22.5% | 315.0 |
| chien_forney_mbuc | gf_mul | 20,475 | 1,289,925 | 22.5% | 63.0 |
| reverse_eea | eea_step | 222 | 2,109,450 | 36.8% | 9,502.0 |
| reverse_eea | multiply_and_add_or_sub | 222 | 1,613,222 | 28.2% | 7,266.8 |
| reverse_eea | sweep_positions | 222 | 1,436,954 | 25.1% | 6,472.8 |
| reverse_eea | c_gf_mul | 16,204 | 1,215,300 | 21.2% | 75.0 |
| reverse_eea | gf_mul | 18,868 | 1,188,684 | 20.8% | 63.0 |
| reverse_eea | shift_b_array_right | 222 | 237,376 | 4.1% | 1,069.3 |
| reverse_eea | c_gf_iadd | 16,648 | 199,776 | 3.5% | 12.0 |
| reverse_eea | swap_a_and_b | 222 | 198,246 | 3.5% | 893.0 |
| reverse_eea | quotient_div | 444 | 173,160 | 3.0% | 390.0 |
| reverse_eea | gf_div | 444 | 167,832 | 2.9% | 378.0 |
| reverse_eea | gf_inverse_chain | 444 | 139,860 | 2.4% | 315.0 |
| reverse_eea | unary_iteration | 98,318 | 102,978 | 1.8% | 1.0 |
